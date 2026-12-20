//! UC-88。只允许按顺序推进一次。丢弃阶段对象保留现场。
use super::*;
use std::{fmt, fs::OpenOptions, io::Write};

/// UC-88。单条新记录的两个名字、不可变字节及复读上限。
pub struct Plan {
    temp: Name,
    target: Name,
    bytes: Vec<u8>,
    max: usize,
}

impl Plan {
    /// UC-88。取得计划所有权。宿主另留请求、原布局与计划副本。
    ///
    /// # Errors
    /// 拒绝仅大小写有别的同名、不可表示的预算及超限字节。
    pub fn new(temp: Name, target: Name, bytes: Vec<u8>, max_bytes: usize) -> Result<Self, Fault> {
        budget::<u8>(max_bytes, Stage::Plan)?;
        if bytes.len() > max_bytes {
            return Err(Stage::Plan.fault(Reason::Limit));
        }
        if temp.0.eq_ignore_ascii_case(&target.0) {
            return Err(Stage::Plan.fault(Reason::Conflict));
        }
        Ok(Self {
            temp,
            target,
            bytes,
            max: max_bytes,
        })
    }
}

/// UC-88。临时名处置。与正式名的发布结论独立。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cleanup {
    /// 本次未创建。
    NotCreated,
    /// 清理后按名核实已不存在。
    Removed,
    /// 按双名或待核实流程保留。
    Retained,
    /// 删除或其结果核实失败。
    Failed(Fault),
    /// 无法证明可安全删除，未尝试删除。
    OwnershipUnknown(Fault),
}

/// UC-88。一次链接调用的最远已知事实。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Link {
    /// 未调用。
    NotCalled,
    /// 系统明确拒绝。
    Rejected,
    /// 已调用，效果不明。
    Unknown,
    /// 已知链接成功，未必已确认。
    Linked,
}

/// UC-88。文件操作结论，不决定宿主能否继续写。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Publication {
    /// 本次未发布，可能已建过临时件。
    NotPublished,
    /// 放行后结果待核实。
    Unconfirmed,
    /// 正式对象和字节核实且目录同步成功。
    Confirmed,
}

/// UC-88。保留主因、清理附因及存活的对象证据。禁止据此自动重试。
#[non_exhaustive]
pub struct Failure {
    /// 首要失败。
    pub fault: Fault,
    /// 计划临时名。
    pub temp: Name,
    /// 计划正式名。
    pub target: Name,
    /// 曾成功创建临时件。
    pub temp_created: bool,
    /// 是否调用链接及其结果。
    pub link: Link,
    /// 文件结论。
    pub publication: Publication,
    /// 临时名处理结果。
    pub cleanup: Cleanup,
    /// 可保留的自有临时对象证据。
    pub temp_object: Option<Box<Object>>,
    /// 成功复读后保留的正式对象。
    pub object: Option<Box<Object>>,
}

impl fmt::Debug for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Failure")
            .field("fault", &self.fault)
            .field("link", &self.link)
            .field("publication", &self.publication)
            .field("cleanup", &self.cleanup)
            .finish_non_exhaustive()
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.publication, self.fault)
    }
}

impl std::error::Error for Failure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.fault)
    }
}

/// UC-88。正式对象和计划逐字节一致且目录同步成功。维护状态另查 cleanup。
#[non_exhaustive]
pub struct Receipt {
    /// 计划临时名。
    pub temp: Name,
    /// 已确认的正式名。
    pub target: Name,
    /// 本次写入的对象。
    pub temp_object: Object,
    /// 正式名复读的对象。
    pub object: Object,
    /// 文件已确认。
    pub publication: Publication,
    /// 临时名处理结果。
    pub cleanup: Cleanup,
}

struct Attempt<'a> {
    lease: &'a mut Lease,
    plan: Plan,
}

/// UC-88。写入、同步、关闭写句柄并复读完成，尚未放行。
#[must_use = "丢弃将保留现场"]
pub struct Prepared<'a> {
    attempt: Attempt<'a>,
    temp: Record,
}

/// UC-88。已链接，允许一次早清理。
#[must_use = "丢弃将保留未确认的发布"]
pub struct Linked<'a> {
    prepared: Prepared<'a>,
    cleanup: Cleanup,
}

/// UC-88。已按正式名复读。待宿主核实语义与布局，尚未目录确认。
#[must_use = "丢弃将保留未确认的发布"]
pub struct Verified<'a> {
    linked: Linked<'a>,
    record: Record,
}

impl Attempt<'_> {
    fn fail(
        self,
        fault: Fault,
        link: Link,
        cleanup: Cleanup,
        temp: Option<Object>,
        object: Option<Object>,
    ) -> Failure {
        Failure {
            temp: self.plan.temp,
            target: self.plan.target,
            publication: match link {
                Link::NotCalled | Link::Rejected => Publication::NotPublished,
                Link::Unknown | Link::Linked => Publication::Unconfirmed,
            },
            temp_created: cleanup != Cleanup::NotCreated,
            link,
            fault,
            cleanup,
            temp_object: temp.map(Box::new),
            object: object.map(Box::new),
        }
    }

    fn path(&self, name: &Name) -> PathBuf {
        self.lease.directory().0.path.join(&name.0)
    }

    #[cfg(test)]
    fn inject(&self, stage: Stage) -> Result<usize, Fault> {
        (self.lease.inject)(stage, &self.lease.directory().0.path).map_err(|e| stage.io(e))
    }

    fn create(&self) -> Result<File, Fault> {
        let lock = &self.lease.name.0;
        if self.plan.temp.0.eq_ignore_ascii_case(lock)
            || self.plan.target.0.eq_ignore_ascii_case(lock)
        {
            return Err(Stage::Plan.fault(Reason::Conflict));
        }
        self.lease.check()?;
        let mut op = OpenOptions::new();
        op.create_new(true).read(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            op.mode(0o600);
        }
        op.open(self.path(&self.plan.temp))
            .map_err(|e| Stage::CreateTemp.io(e))
    }

    // 写句柄仍存活时取得只读身份，避免关闭到重开期间身份编号被复用。
    fn pin(&self, writer: &File) -> Result<Object, Fault> {
        let stage = Stage::CreateTemp;
        let original = handle(writer, false, stage)?;
        let object = self.lease.directory().inspect(&self.plan.temp)?;
        if object.key != original.key || original.links != 1 || !object.is_empty() {
            return Err(stage.fault(Reason::Changed));
        }
        Ok(object)
    }

    fn write(&self, mut writer: File, written: &mut usize) -> Result<(), Fault> {
        self.lease.check()?;
        while *written < self.plan.bytes.len() {
            let bytes = &self.plan.bytes[*written..];
            #[cfg(test)]
            let bytes = &bytes[..bytes.len().min(self.inject(Stage::Write)?)];
            match writer.write(bytes) {
                Ok(0) => return Err(Stage::Write.io(io::ErrorKind::WriteZero.into())),
                Ok(n) => *written += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(Stage::Write.io(e)),
            }
        }
        #[cfg(test)]
        self.inject(Stage::FileSync)?;
        writer.sync_all().map_err(|e| Stage::FileSync.io(e))
    }

    fn read_match(
        &self,
        name: &Name,
        object: &Object,
        expected: &[u8],
        links: u64,
        stage: Stage,
    ) -> Result<Record, Fault> {
        self.lease.check()?;
        let record = self
            .lease
            .directory()
            .read(name, self.plan.max)
            .map_err(|e| Fault { stage, ..e })?;
        if !record.object.same_file(object) || record.object.links()? != links {
            return Err(stage.fault(Reason::Changed));
        }
        if record.bytes() != expected {
            return Err(stage.fault(Reason::Mismatch));
        }
        self.lease.check()?;
        Ok(record)
    }

    fn absent(&self, stage: Stage) -> Result<(), Fault> {
        match fs::symlink_metadata(self.path(&self.plan.temp)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(stage.io(e)),
            Ok(_) => Err(stage.fault(Reason::Changed)),
        }
    }

    // 仅限同根的协作写者。删除前验证临时件及链接后的正式名，不能消除恶意换件窗口。
    fn cleanup(&self, object: &Object, expected: &[u8], linked: bool) -> Cleanup {
        let stage = Stage::Cleanup;
        let check = || {
            self.read_match(
                &self.plan.temp,
                object,
                expected,
                if linked { 2 } else { 1 },
                stage,
            )?;
            if linked {
                self.lease.directory().recheck(&self.plan.target, object)?;
            }
            self.lease.directory().recheck(&self.plan.temp, object)?;
            self.lease.check()
        };
        if let Err(e) = check() {
            return Cleanup::OwnershipUnknown(e);
        }
        #[cfg(test)]
        if let Err(e) = self.inject(stage) {
            return Cleanup::Failed(e);
        }
        let remove = fs::remove_file(self.path(&self.plan.temp))
            .map_err(|e| stage.io(e))
            .and_then(|()| self.lease.check())
            .and_then(|()| self.absent(stage));
        match remove {
            Ok(()) => Cleanup::Removed,
            Err(e) => Cleanup::Failed(e),
        }
    }
}

impl Lease {
    /// UC-88。仅供已最终授权且无需中途撤销的请求。尝试早清理。
    ///
    /// # Errors
    /// 返回最远链接事实、主因及清理结果。未确认时停写核实。
    pub fn put_new(&mut self, plan: Plan) -> Result<Receipt, Failure> {
        let mut linked = self.prepare(plan)?.publish()?;
        let _ = linked.cleanup_temp();
        linked.verify()?.confirm()
    }

    /// UC-88。独占创建临时名，写完、同步并复读。宿主须先核对布局。
    ///
    /// 同一独占不能同时准备两个请求。
    /// ```compile_fail,E0499
    /// use trellia_storage::{Lease, Plan};
    /// fn twice(lease:&mut Lease,a:Plan,b:Plan){
    ///     let first=lease.prepare(a).unwrap();
    ///     let second=lease.prepare(b).unwrap();
    ///     drop((first,second));
    /// }
    /// ```
    ///
    /// # Errors
    /// 名字冲突、锁失效、写入或复读失败。只尝试清理可核实的自有临时名。
    pub fn prepare(&mut self, plan: Plan) -> Result<Prepared<'_>, Failure> {
        let attempt = Attempt { lease: self, plan };
        let writer = match attempt.create() {
            Ok(f) => f,
            Err(e) => {
                return Err(attempt.fail(e, Link::NotCalled, Cleanup::NotCreated, None, None));
            }
        };
        let pinned = match attempt.pin(&writer) {
            Ok(o) => o,
            Err(e) => {
                return Err(attempt.fail(
                    e,
                    Link::NotCalled,
                    Cleanup::OwnershipUnknown(e),
                    None,
                    None,
                ));
            }
        };
        let mut written = 0;
        let result = attempt.write(writer, &mut written).and_then(|()| {
            #[cfg(test)]
            attempt.inject(Stage::Prepare)?;
            attempt.read_match(
                &attempt.plan.temp,
                &pinned,
                &attempt.plan.bytes,
                1,
                Stage::Prepare,
            )
        });
        match result {
            Ok(temp) => Ok(Prepared { attempt, temp }),
            Err(e) => {
                let cleanup = attempt.cleanup(&pinned, &attempt.plan.bytes[..written], false);
                Err(attempt.fail(e, Link::NotCalled, cleanup, Some(pinned), None))
            }
        }
    }
}

impl<'a> Prepared<'a> {
    /// UC-88。持锁的只读目录。
    #[must_use]
    pub fn directory(&self) -> &Directory {
        self.attempt.lease.directory()
    }
    /// UC-88。计划临时名。
    #[must_use]
    pub fn temp(&self) -> &Name {
        &self.attempt.plan.temp
    }
    /// UC-88。计划正式名。
    #[must_use]
    pub fn target(&self) -> &Name {
        &self.attempt.plan.target
    }
    /// UC-88。临时名复读的对象。
    #[must_use]
    pub fn temp_object(&self) -> &Object {
        self.temp.object()
    }
    /// UC-88。临时名实际复读的字节。
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.temp.bytes()
    }

    /// UC-88。撤销胜出。未调用链接，仅尝试清理自有临时名。
    #[must_use]
    pub fn abort(self) -> Cleanup {
        self.attempt
            .cleanup(self.temp_object(), self.bytes(), false)
    }

    fn link(&self) -> Result<(), (Fault, Link)> {
        fs::hard_link(
            self.attempt.path(self.temp()),
            self.attempt.path(self.target()),
        )
        .map_err(|e| {
            let fault = Stage::Link.io(e);
            let link = match fault.reason {
                Reason::Conflict | Reason::Denied | Reason::Unsupported => Link::Rejected,
                _ => Link::Unknown,
            };
            (fault, link)
        })?;
        // 模拟系统执行了链接，但调用方未收到明确结果。
        #[cfg(test)]
        self.attempt
            .inject(Stage::Link)
            .map_err(|e| (e, Link::Unknown))?;
        Ok(())
    }

    /// UC-88。宿主先记下目标并赢得放行，再调用一次。
    ///
    /// ```compile_fail,E0382
    /// use trellia_storage::Prepared;
    /// fn twice(p: Prepared<'_>){
    ///     let _ = p.publish();
    ///     let _ = p.publish();
    /// }
    /// ```
    ///
    /// # Errors
    /// 复核、链接失败。结果不明时保留现场，禁止重发。
    pub fn publish(self) -> Result<Linked<'a>, Failure> {
        let (fault, link) = match self.attempt.read_match(
            self.temp(),
            self.temp_object(),
            &self.attempt.plan.bytes,
            1,
            Stage::Link,
        ) {
            Err(e) => (e, Link::NotCalled),
            Ok(_) => match self.link() {
                Ok(()) => {
                    return Ok(Linked {
                        prepared: self,
                        cleanup: Cleanup::Retained,
                    });
                }
                Err(failure) => failure,
            },
        };
        let cleanup = if link == Link::Unknown {
            Cleanup::Retained
        } else {
            self.attempt
                .cleanup(self.temp_object(), self.bytes(), false)
        };
        Err(self
            .attempt
            .fail(fault, link, cleanup, Some(self.temp.object), None))
    }
}

impl<'a> Linked<'a> {
    /// UC-88。持锁的只读目录。
    #[must_use]
    pub fn directory(&self) -> &Directory {
        self.prepared.directory()
    }
    /// UC-88。计划临时名。
    #[must_use]
    pub fn temp(&self) -> &Name {
        self.prepared.temp()
    }
    /// UC-88。计划正式名。
    #[must_use]
    pub fn target(&self) -> &Name {
        self.prepared.target()
    }
    /// UC-88。临时名复读的对象，清理后仍保活。
    #[must_use]
    pub fn temp_object(&self) -> &Object {
        self.prepared.temp_object()
    }

    /// UC-88。早清理仅执行一次。重复调用只返回既有结果。
    #[must_use]
    pub fn cleanup_temp(&mut self) -> Cleanup {
        if self.cleanup == Cleanup::Retained {
            self.cleanup =
                self.prepared
                    .attempt
                    .cleanup(self.temp_object(), self.prepared.bytes(), true);
        }
        self.cleanup
    }

    fn fail(self, e: Fault, object: Option<Object>) -> Failure {
        self.prepared.attempt.fail(
            e,
            Link::Linked,
            self.cleanup,
            Some(self.prepared.temp.object),
            object,
        )
    }

    /// UC-88。宿主拒绝本次布局，保留发布事实。
    #[must_use]
    pub fn stop(self) -> Failure {
        self.fail(Stage::Stop.fault(Reason::Stopped), None)
    }

    fn reread(&self, stage: Stage) -> Result<Record, Fault> {
        let attempt = &self.prepared.attempt;
        let removed = self.cleanup == Cleanup::Removed;
        let record = attempt.read_match(
            self.target(),
            self.temp_object(),
            &attempt.plan.bytes,
            if removed { 1 } else { 2 },
            stage,
        )?;
        if removed {
            attempt.absent(stage)?;
        } else {
            self.directory().recheck(self.temp(), self.temp_object())?;
        }
        attempt.lease.check()?;
        Ok(record)
    }

    /// UC-88。按正式名重新核对计划字节、对象和临时名关系。
    ///
    /// # Errors
    /// 名字、对象、数据或独占异常均为未确认。
    pub fn verify(self) -> Result<Verified<'a>, Failure> {
        match self.reread(Stage::Verify) {
            Ok(record) => Ok(Verified {
                linked: self,
                record,
            }),
            Err(e) => Err(self.fail(e, None)),
        }
    }
}

impl Verified<'_> {
    /// UC-88。持锁的只读目录。
    #[must_use]
    pub fn directory(&self) -> &Directory {
        self.linked.directory()
    }
    /// UC-88。计划临时名。
    #[must_use]
    pub fn temp(&self) -> &Name {
        self.linked.temp()
    }
    /// UC-88。计划正式名。
    #[must_use]
    pub fn target(&self) -> &Name {
        self.linked.target()
    }
    /// UC-88。临时名复读的对象。
    #[must_use]
    pub fn temp_object(&self) -> &Object {
        self.linked.temp_object()
    }
    /// UC-88。正式名实际复读的字节。
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        self.record.bytes()
    }
    /// UC-88。正式名复读的对象。
    #[must_use]
    pub fn object(&self) -> &Object {
        self.record.object()
    }

    /// UC-88。宿主拒绝语义或布局，保留已核实的对象。
    #[must_use]
    pub fn stop(self) -> Failure {
        self.linked
            .fail(Stage::Stop.fault(Reason::Stopped), Some(self.record.object))
    }

    fn sync(&self) -> Result<(), Fault> {
        self.linked.reread(Stage::Confirm)?;
        #[cfg(test)]
        self.linked.prepared.attempt.inject(Stage::Sync)?;
        self.directory().sync()?;
        self.linked.reread(Stage::Confirm)?;
        Ok(())
    }

    /// UC-88。宿主核实语义后在目录同步前后复核计划和名字关系。
    ///
    /// # Errors
    /// 复核或同步失败均为未确认，保留早清理结果。
    pub fn confirm(self) -> Result<Receipt, Failure> {
        if let Err(e) = self.sync() {
            return Err(self.linked.fail(e, Some(self.record.object)));
        }
        let plan = self.linked.prepared.attempt.plan;
        Ok(Receipt {
            temp: plan.temp,
            target: plan.target,
            temp_object: self.linked.prepared.temp.object,
            object: self.record.object,
            publication: Publication::Confirmed,
            cleanup: self.linked.cleanup,
        })
    }
}
