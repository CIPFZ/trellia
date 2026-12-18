//! UC-86。独占从建档或打开开始，覆盖发布、核对、清理和待收结果。
use super::*;
use fs_io::{Key, by_handle, directory, key, layout, links, stat};
use std::fs;

fn formal(v: u64) -> String {
    format!("profile.{}", v % 3)
}
fn file_key(f: &File) -> Result<Key> {
    key(&by_handle(f, false)?)
}
fn directory_key(root: &File, path: &Path) -> Result<Key> {
    let k = key(&by_handle(root, true)?)?;
    if k != key(&directory(path)?)? {
        return Err(Error::Conflict);
    }
    Ok(k)
}

#[derive(Debug)]
pub(super) struct Publication {
    state: State,
    linked: bool,
}

// 保存相邻代完整内容及物理身份，另保留句柄，避免同名换件复用编号。
#[derive(Debug, PartialEq, Eq)]
struct Row {
    state: State,
    key: Key,
}
#[derive(Default, Debug)]
pub(super) struct Set {
    rows: Vec<Row>,
    temp: Option<Key>,
    pins: Vec<File>,
}
impl Set {
    fn head(&self) -> Result<&Row> {
        self.rows.last().ok_or(Error::Incomplete)
    }
    fn links(&self) -> Result<()> {
        if self.pins.len() != self.rows.len() + usize::from(self.temp.is_some()) {
            return Err(Error::Conflict);
        }
        for (row, file) in self.rows.iter().zip(&self.pins) {
            let paired = row.state.v == self.head()?.state.v && self.temp == Some(row.key);
            if links(&by_handle(file, false)?)? != if paired { 2 } else { 1 } {
                return Err(Error::Conflict);
            }
        }
        Ok(())
    }
}
fn same(a: &[Row], b: &[Row]) -> Result<()> {
    if a != b {
        return Err(Error::Conflict);
    }
    Ok(())
}
impl Store {
    fn pins(&self) -> Result<Key> {
        let k = directory_key(&self.root, &self.dir)?;
        self.lock.check(&self.dir.join(LOCK))?;
        let (anchor, b) = fs_io::read(&self.dir.join(ANCHOR), 40)?;
        if file_key(&anchor)? != file_key(&self.anchor)?
            || links(&by_handle(&anchor, false)?)? != 1
            || codec::identity(&b)? != self.id
        {
            return Err(Error::Conflict);
        }
        Ok(k)
    }
    fn sync_dir(&self) -> Result<()> {
        fs_io::sync_dir(&self.dir, self.pins()?, &self.lock)
    }
    fn scan(&self) -> Result<Set> {
        self.pins()?;
        let mut pairs = Vec::new();
        let mut temp = None;
        for name in layout(&self.dir)? {
            let path = self.dir.join(&name);
            match name.as_str() {
                ANCHOR | LOCK => continue,
                TEMP => temp = Some(fs_io::read(&path, codec::RECORD)?.0),
                _ => {
                    let (file, bytes) = fs_io::read(&path, codec::RECORD)?;
                    let state = State::decode(&bytes)?;
                    if formal(state.v) != name {
                        return Err(Error::Invalid);
                    }
                    pairs.push((
                        Row {
                            key: file_key(&file)?,
                            state,
                        },
                        file,
                    ));
                }
            }
        }
        pairs.sort_by_key(|(r, _)| r.state.v);
        let (rows, mut pins): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
        let temp = if let Some(temp) = temp {
            let k = file_key(&temp)?;
            pins.push(temp);
            Some(k)
        } else {
            None
        };
        if rows.len() == 1 && rows[0].state.v != 1 {
            return Err(Error::Invalid);
        }
        let mut prev = None;
        for row in &rows {
            let s = &row.state;
            let path = codec::validate(&self.chapter, s, self.id)?;
            if let Some((old, route)) = prev {
                codec::adjacent(old, &route, s, &path)?
            }
            prev = Some((s, path));
        }
        self.pins()?;
        Ok(Set { rows, temp, pins })
    }
    // 原布局或“完整原布局 + 本次创建的计划代”，不接受第三种状态。
    fn authorize(&self, set: &Set) -> Result<()> {
        set.links()?;
        if let Some(candidate) = &self.candidate
            && let Some((last, rest)) = set.rows.split_last()
            && last.state == candidate.state
        {
            let (mine, _) = self.owned.as_ref().ok_or(Error::Conflict)?;
            if last.key != file_key(mine)? || set.temp != Some(file_key(mine)?) {
                return Err(Error::Conflict);
            }
            return same(rest, &self.stable.rows);
        }
        // 已知链接成功后，不再允许把退回旧代判为从未发布。
        if self.candidate.as_ref().is_some_and(|p| p.linked)
            || (self.owned.is_none() && self.stable.temp != set.temp)
            || (self.owned.is_some() && set.temp.is_none())
        {
            return Err(Error::Conflict);
        }
        same(&set.rows, &self.stable.rows)
    }
    fn remove(&self, name: &str, expected: Key, n: u64) -> Result<()> {
        self.pins()?;
        let path = self.dir.join(name);
        let m = stat(&path)?;
        if key(&m)? != expected || links(&m)? != n {
            return Err(Error::Conflict);
        }
        fs::remove_file(path)?;
        Ok(())
    }
    fn identifiable(&self, set: &Set) -> Result<()> {
        set.links()?;
        let Some(k) = set.temp else {
            return Ok(());
        };
        let head = set.head()?;
        let (actual, bytes) = fs_io::read(&self.dir.join(TEMP), codec::RECORD)?;
        if file_key(&actual)? != k {
            return Err(Error::Conflict);
        }
        let paired = k == head.key;
        if links(&by_handle(&actual, false)?)? != if paired { 2 } else { 1 } {
            return Err(Error::Conflict);
        }
        if let Some((mine, plan)) = &self.owned
            && (file_key(mine)? != k || !plan.starts_with(&bytes))
        {
            return Err(Error::Conflict);
        }
        if paired {
            return if bytes == head.state.encode()? {
                Ok(())
            } else {
                Err(Error::Conflict)
            };
        }
        if self.owned.is_some() {
            return Ok(());
        }
        // 冷启无法证明残片归属，只清理可验证的完整相邻计划。
        let proposed = State::decode(&bytes)?;
        let old = codec::validate(&self.chapter, &head.state, self.id)?;
        let new = codec::validate(&self.chapter, &proposed, self.id)?;
        codec::adjacent(&head.state, &old, &proposed, &new)
    }
    fn tidy(&mut self) -> Result<()> {
        #[cfg(test)]
        tests::hit(&self.probe, "confirmed")?;
        self.identifiable(&self.stable)?;
        if self.stable.temp.is_none() && self.stable.rows.len() < 3 {
            return Ok(());
        }
        // Windows 可能延迟解除链接，直至相关文件的最后一个句柄关闭。
        // 仅释放正式代与临时件的句柄，独占锁、锚和目录一直保留。再次按名核实再删除。
        self.owned = None;
        self.stable.pins.clear();
        if let Some(temp) = self.stable.temp {
            let paired = temp == self.stable.head()?.key;
            self.remove(TEMP, temp, if paired { 2 } else { 1 })?;
            #[cfg(test)]
            tests::hit(&self.probe, "temp_removed")?;
        }
        if self.stable.rows.len() == 3 {
            let now = self.scan()?;
            now.links()?;
            same(&now.rows, &self.stable.rows)?;
            if now.temp.is_some() {
                return Err(Error::Conflict);
            }
            drop(now);
            let old = &self.stable.rows[0];
            self.remove(&formal(old.state.v), old.key, 1)?;
            self.stable.rows.remove(0);
            #[cfg(test)]
            tests::hit(&self.probe, "pruned")?;
        }
        self.sync_dir()?;
        #[cfg(test)]
        tests::hit(&self.probe, "cleaned")?;
        let cleaned = self.scan()?;
        cleaned.links()?;
        same(&cleaned.rows, &self.stable.rows)?;
        if cleaned.temp.is_some() {
            return Err(Error::Conflict);
        }
        self.stable = cleaned;
        Ok(())
    }
    fn finish(&mut self, set: Set) -> Result<()> {
        self.stable = set;
        self.candidate = None;
        if self.tidy().is_err() {
            self.writable = false;
            return Err(Error::Cleanup);
        }
        self.owned = None;
        Ok(())
    }
    fn publish(&mut self, new: &State, permit: &Permit) -> Result<()> {
        if !permit.valid(&self.lock.access) {
            return Err(Error::Cancelled);
        }
        let path = self.dir.join(TEMP);
        let target = self.dir.join(formal(new.v));
        let b = new.encode()?;
        let before = self.scan()?;
        before.links()?;
        same(&before.rows, &self.stable.rows)?;
        if before.temp.is_some() || before.rows.len() > 2 {
            return Err(Error::Conflict);
        }
        drop(before);
        #[cfg(test)]
        tests::hit(&self.probe, "create")?;
        let mut f = fs_io::create(&path)?;
        let k = file_key(&f)?;
        let pin = File::open(&path)?;
        if file_key(&pin)? != k {
            return Err(Error::Conflict);
        }
        self.owned = Some((pin, b.clone()));
        let split = b.len() / 2;
        self.lock.write(&mut f, &b[..split])?;
        #[cfg(test)]
        tests::hit(&self.probe, "half")?;
        if links(&by_handle(&f, false)?)? != 1 {
            return Err(Error::Conflict);
        }
        self.lock.write(&mut f, &b[split..])?;
        #[cfg(test)]
        tests::hit(&self.probe, "written")?;
        self.lock.sync(&f, false)?;
        drop(f);
        #[cfg(test)]
        tests::hit(&self.probe, "synced")?;
        let (opened, actual) = fs_io::read(&path, codec::RECORD)?;
        if file_key(&opened)? != k || actual != b || State::decode(&actual)? != *new {
            return Err(Error::Conflict);
        }
        drop(opened);
        let now = self.scan()?;
        now.links()?;
        same(&now.rows, &self.stable.rows)?;
        if now.temp != Some(k) || links(&stat(&path)?)? != 1 {
            return Err(Error::Conflict);
        }
        drop(now);
        if directory(&self.dir)?.meta.permissions().readonly() {
            return Err(Error::ReadOnly);
        }
        #[cfg(test)]
        tests::hit(&self.probe, "before_link")?;
        permit.enter()?;
        self.candidate = Some(Publication {
            state: new.clone(),
            linked: false,
        });
        // 进入发布段后，任何错误均须显式核对，包括链接可能生效却返回错误。
        let confirmed = (|| -> Result<Set> {
            #[cfg(test)]
            tests::hit(&self.probe, "permit")?;
            let guarded = self.scan()?;
            guarded.links()?;
            same(&guarded.rows, &self.stable.rows)?;
            if guarded.temp != Some(k) {
                return Err(Error::Conflict);
            }
            let (temp, bytes) = fs_io::read(&path, codec::RECORD)?;
            if file_key(&temp)? != k || bytes != b || links(&by_handle(&temp, false)?)? != 1 {
                return Err(Error::Conflict);
            }
            fs::hard_link(&path, &target)?;
            self.candidate.as_mut().ok_or(Error::Conflict)?.linked = true;
            #[cfg(test)]
            tests::hit(&self.probe, "linked")?;
            let set = self.scan()?;
            self.authorize(&set)?;
            if set.head()?.state != *new {
                return Err(Error::Conflict);
            }
            #[cfg(test)]
            tests::hit(&self.probe, "reopened")?;
            self.sync_dir()?;
            Ok(set)
        })()
        .map_err(|_| Error::Unknown)?;
        self.finish(confirmed)
    }
    pub(in super::super) fn create(
        empty: Empty,
        chapter: Arc<Chapter>,
        initial: Vec<u8>,
        permit: &Permit,
    ) -> Result<(Self, State)> {
        let Empty {
            root,
            dir,
            access,
            #[cfg(test)]
            fill,
            #[cfg(test)]
            probe,
        } = empty;
        if !permit.valid(&access) {
            return Err(Error::Cancelled);
        }
        directory_key(&root, &dir)?;
        if !layout(&dir)?.is_empty() {
            return Err(Error::Conflict);
        }
        if root.metadata()?.permissions().readonly() {
            return Err(Error::ReadOnly);
        }
        codec::chapter(&chapter, &initial)?;
        let id = identity::issue(
            #[cfg(test)]
            fill,
        )
        .map_err(|_| Error::Entropy)?;
        let first = State {
            player: id.0,
            generation: id.1,
            v: 1,
            n: 0,
            first: 0,
            current: initial,
            kind: Kind::Init,
            bookmark: None,
            bookmark_v: 0,
        };
        codec::validate(&chapter, &first, id)?;
        let bytes = codec::anchor(id)?;
        if !permit.valid(&access) {
            return Err(Error::Cancelled);
        }
        let lock = fs_io::acquire(&dir.join(LOCK), true, access)?;
        #[cfg(test)]
        tests::hit(&probe, "lock")?;
        directory_key(&root, &dir)?;
        if layout(&dir)? != [LOCK] {
            return Err(Error::Conflict);
        }
        lock.check(&dir.join(LOCK))?;
        let mut anchor = fs_io::create(&dir.join(ANCHOR)).map_err(|_| Error::Incomplete)?;
        lock.write(&mut anchor, &bytes[..20])
            .map_err(|_| Error::Incomplete)?;
        #[cfg(test)]
        tests::hit(&probe, "anchor_half")?;
        if links(&by_handle(&anchor, false)?)? != 1 {
            return Err(Error::Conflict);
        }
        lock.write(&mut anchor, &bytes[20..])
            .map_err(|_| Error::Incomplete)?;
        lock.sync(&anchor, false).map_err(|_| Error::Incomplete)?;
        #[cfg(test)]
        tests::hit(&probe, "anchor_synced")?;
        let mut store = Self {
            dir,
            root,
            anchor,
            chapter,
            lock,
            id,
            stable: Set::default(),
            owned: None,
            candidate: None,
            writable: true,
            #[cfg(test)]
            probe,
        };
        store.sync_dir().map_err(|_| Error::Incomplete)?;
        #[cfg(test)]
        tests::hit(&store.probe, "anchor")?;
        match store.publish(&first, permit) {
            Ok(()) | Err(Error::Cleanup) => Ok((store, first)),
            Err(Error::Unknown) => Err(Error::Unknown),
            Err(_) => Err(Error::Incomplete),
        }
    }
    pub(in super::super) fn open(path: &Path, chapter: Arc<Chapter>) -> Result<(Self, State)> {
        let root = fs_io::open_directory(path)?;
        if !layout(path)?.iter().any(|n| n == LOCK) {
            return Err(Error::Invalid);
        }
        let lock = fs_io::acquire(&path.join(LOCK), false, Arc::new(()))?;
        directory_key(&root, path)?;
        let names = layout(path)?;
        if !names
            .iter()
            .any(|name| matches!(name.as_str(), "profile.0" | "profile.1" | "profile.2"))
        {
            return Err(Error::Incomplete);
        }
        let (anchor, bytes) = fs_io::read(&path.join(ANCHOR), 40)?;
        let id = codec::identity(&bytes)?;
        let mut store = Self {
            dir: path.into(),
            root,
            anchor,
            chapter,
            lock,
            id,
            stable: Set::default(),
            owned: None,
            candidate: None,
            writable: false,
            #[cfg(test)]
            probe: None,
        };
        let set = store.scan()?;
        let state = set.head()?.state.clone();
        codec::chapter(&store.chapter, &state.current)?;
        store.writable = !store.root.metadata()?.permissions().readonly()
            && store.sync_dir().is_ok()
            && store.identifiable(&set).is_ok();
        store.pins()?;
        store.stable = set;
        Ok((store, state))
    }
    pub(in super::super) fn verify(&self) -> Result<State> {
        let set = self.scan()?;
        self.authorize(&set)?;
        self.identifiable(&set)?;
        self.sync_dir()?;
        Ok(set.head()?.state.clone())
    }
    pub(in super::super) fn maintain(&mut self) -> Result<()> {
        if !self.writable {
            return Err(Error::ReadOnly);
        }
        let set = self.scan()?;
        self.authorize(&set)?;
        self.identifiable(&set)?;
        self.sync_dir()?;
        self.finish(set)
    }
    pub(in super::super) fn commit(
        &mut self,
        old: &State,
        new: &State,
        permit: &Permit,
    ) -> Result<()> {
        if !self.writable {
            return Err(Error::ReadOnly);
        }
        if self.candidate.is_some() {
            return Err(Error::Unknown);
        }
        if self.stable.rows.last().map(|r| &r.state) != Some(old) {
            return Err(Error::Conflict);
        }
        let route = codec::validate(&self.chapter, old, self.id)?;
        let next = codec::validate(&self.chapter, new, self.id)?;
        codec::adjacent(old, &route, new, &next)?;
        self.publish(new, permit)
    }
}
