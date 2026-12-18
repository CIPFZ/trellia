//! UC-86。定长头、规范 UC-82 快照与相邻代校验。
use super::{Chapter, Error, Kind, Result, State};
use std::sync::Arc;
use trellia::story::{Session, Snapshot};

pub(super) const LIMIT: usize = 1024 * 1024;
pub(super) const RECORD: usize = 2 * LIMIT + 88;
const RULE: u64 = 0x464f475249563031;
const IDS: &[u8; 8] = b"TRG048I1";
const MAGIC: &[u8; 8] = b"TRG048P1";

fn valid(b: bool) -> Result<()> {
    b.then_some(()).ok_or(Error::Invalid)
}
pub(super) fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(14695981039346656037, |n, &b| {
        (n ^ u64::from(b)).wrapping_mul(1099511628211)
    })
}
fn append(out: &mut Vec<u8>, nums: &[u64]) {
    for n in nums {
        out.extend(n.to_le_bytes())
    }
}
fn seal(mut out: Vec<u8>) -> Vec<u8> {
    out.extend(checksum(&out).to_le_bytes());
    out
}
fn num(b: &[u8], at: usize) -> u64 {
    // 仅在定长头通过长度检查后读取整数。
    u64::from_le_bytes(std::array::from_fn(|offset| b[at + offset]))
}
fn checked(b: &[u8], magic: &[u8; 8]) -> Result<()> {
    valid(
        b.len() >= 40
            && &b[..8] == magic
            && num(b, 8) == RULE
            && num(b, b.len() - 8) == checksum(&b[..b.len() - 8])
            && super::identity::valid((num(b, 16), num(b, 24))),
    )
}

pub(super) fn anchor(id: (u64, u64)) -> Result<Vec<u8>> {
    valid(super::identity::valid(id))?;
    let mut b = IDS.to_vec();
    append(&mut b, &[RULE, id.0, id.1]);
    Ok(seal(b))
}
pub(super) fn identity(b: &[u8]) -> Result<(u64, u64)> {
    valid(b.len() == 40)?;
    checked(b, IDS)?;
    Ok((num(b, 16), num(b, 24)))
}

impl State {
    pub(super) fn encode(&self) -> Result<Vec<u8>> {
        valid(super::identity::valid((self.player, self.generation)))?;
        let mut b = MAGIC.to_vec();
        append(
            &mut b,
            &[
                RULE,
                self.player,
                self.generation,
                self.v,
                self.n,
                self.first,
                self.bookmark_v,
                self.kind as u64,
            ],
        );
        let mark = self.bookmark.as_deref().unwrap_or_default();
        valid(
            !self.current.is_empty()
                && self.current.len() <= LIMIT
                && mark.len() <= LIMIT
                && !self.bookmark.as_ref().is_some_and(Vec::is_empty),
        )?;
        for bytes in [&self.current[..], mark] {
            b.extend(
                u32::try_from(bytes.len())
                    .map_err(|_| Error::Invalid)?
                    .to_le_bytes(),
            );
        }
        b.extend(&self.current);
        b.extend(mark);
        Ok(seal(b))
    }
    pub(super) fn decode(b: &[u8]) -> Result<Self> {
        valid((88..=RECORD).contains(&b.len()))?;
        checked(b, MAGIC)?;
        let word =
            |i: usize| u32::from_le_bytes(std::array::from_fn(|offset| b[i + offset])) as usize;
        let (n, m) = (word(72), word(76));
        valid(n > 0 && n <= LIMIT && m <= LIMIT && n + m + 88 == b.len())?;
        let kind = match num(b, 64) {
            0 => Kind::Init,
            1 => Kind::Step,
            2 => Kind::Back,
            3 => Kind::Restart,
            4 => Kind::Save,
            5 => Kind::Load,
            6 => Kind::Confirm,
            _ => return Err(Error::Invalid),
        };
        Ok(State {
            player: num(b, 16),
            generation: num(b, 24),
            v: num(b, 32),
            n: num(b, 40),
            first: num(b, 48),
            bookmark_v: num(b, 56),
            kind,
            current: b[80..80 + n].to_vec(),
            bookmark: (m > 0).then(|| b[80 + n..80 + n + m].to_vec()),
        })
    }
}

// 内置图无环，完整路径均能放入历史。只借临时会话读取路径，不重放动作。
#[derive(Debug)]
pub(super) struct Route(Vec<String>);
fn route(ch: &Arc<Chapter>, b: &[u8], lit: bool, available: u64) -> Result<Route> {
    valid(!b.is_empty() && b.len() <= LIMIT)?;
    let snap = Snapshot::decode(ch, b).map_err(|_| Error::Invalid)?;
    valid(snap.encode().map_err(|_| Error::Invalid)? == b)?;
    let s = Session::resume(ch.clone(), &snap).map_err(|_| Error::Invalid)?;
    let view = s.view();
    let mut path: Vec<_> = view.history().map(|e| e.from.node().to_owned()).collect();
    path.push(view.point().node().to_owned());
    valid(
        !view.truncated()
            && path.len() <= 7
            // 内置图逐层前进，首次经过每层时尚未读过，快进不能提前首次到达。
            && path.len() as u64 <= available
            && path[0] == "S1"
            && (view.point().node() != "E1" || lit),
    )?;
    Ok(Route(path))
}
pub(super) fn chapter(ch: &Arc<Chapter>, raw: &[u8]) -> Result<()> {
    let fixed = Chapter::from_ron(super::super::super::FOG).map_err(|_| Error::Invalid)?;
    valid(fixed.display_fields().eq(ch.display_fields()))?;
    Snapshot::decode(&fixed, raw).map_err(|_| Error::Invalid)?;
    Ok(())
}
pub(super) fn validate(ch: &Arc<Chapter>, s: &State, id: (u64, u64)) -> Result<Route> {
    valid(
        (s.player, s.generation) == id
            && super::identity::valid(id)
            && s.v > 0
            && s.n < s.v
            && s.first == u64::from(s.n > 0)
            && (s.v == 1) == (s.kind == Kind::Init),
    )?;
    // 书签至少占用一次 Save，当前若为回溯、重开或读取，还要扣除本代。
    // 仅计算到达位置和增添确认的必要代数，不推断已丢弃的操作历史。
    let reserved = u64::from(s.bookmark.is_some())
        + u64::from(matches!(s.kind, Kind::Back | Kind::Restart | Kind::Load));
    let available = s.v.checked_sub(reserved).ok_or(Error::Invalid)?;
    if s.n > 0 {
        // 首次 E1 最早在 v7。每次再次确认至少先回到 S5，再确认一次。
        // 若末代是普通前进，它也不属于此前的确认。用剩余代数作除法，避免 2*n 溢出。
        let first = 7 + u64::from(s.kind == Kind::Step);
        let remaining = available.checked_sub(first).ok_or(Error::Invalid)?;
        valid(s.n - 1 <= remaining / 2)?;
    }
    let current = route(ch, &s.current, s.first > 0, available)?;
    if let Some(mark) = &s.bookmark {
        valid(s.bookmark_v > 0 && s.bookmark_v < s.v)?;
        valid((s.bookmark_v == s.v - 1) == (s.kind == Kind::Save))?;
        route(ch, mark, s.first > 0, s.bookmark_v)?;
    } else {
        valid(s.bookmark_v == 0)?;
    }
    let node = current.0.last().ok_or(Error::Invalid)?.as_str();
    valid(match s.kind {
        Kind::Init => node == "S1" && s.bookmark.is_none(),
        Kind::Restart => node == "S1",
        Kind::Step => node != "S1" && node != "E1",
        Kind::Confirm => node == "E1" && s.n > 0,
        Kind::Save | Kind::Load => s.bookmark.as_ref() == Some(&s.current),
        Kind::Back => true,
    })?;
    Ok(current)
}
pub(super) fn adjacent(a: &State, old: &Route, b: &State, new: &Route) -> Result<()> {
    valid(a.next(b.kind, b.current.clone())? == *b)?;
    let prior = &old.0;
    let after = &new.0;
    let n = prior.len();
    valid(match b.kind {
        Kind::Confirm => {
            prior[n - 1] == "S5"
                && after.starts_with(prior)
                && after.len() == n + 1
                && after[n] == "E1"
        }
        Kind::Step => {
            after.starts_with(prior)
                && (after.len() == n + 1
                    || (after.len() == n + 2
                        && matches!(prior[n - 1].as_str(), "S2" | "S3")
                        && after[n] == "S4"
                        && after[n + 1] == "C2"))
        }
        Kind::Back => prior.starts_with(after),
        Kind::Restart | Kind::Save | Kind::Load => true,
        Kind::Init => false,
    })
}
