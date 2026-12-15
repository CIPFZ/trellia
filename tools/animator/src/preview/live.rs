//! 顺序保留控制、回执和批边界。现场的放置在本次试演期间固定。
use super::*;
struct Batch {
    start: u64,
    end: u64,
    ops: std::ops::Range<usize>,
}
struct Replay {
    instance: Performer,
    next: usize,
    target: u64,
}
pub(super) struct Live {
    instance: Performer,
    placement: Affine2,
    batches: Vec<Batch>,
    ops: Vec<Op>,
    acks: Vec<Ack>,
    history: Vec<Cue>,
    review: Option<Performer>,
    pending: Option<Replay>,
    pub(super) max_batches: usize,
}
impl Live {
    fn new(character: Arc<Character>, placement: Affine2) -> Result<Self, Error> {
        let mut instance = Performer::new(character, 1)?;
        instance.inspect_slots();
        instance.evaluate(placement)?;
        Ok(Self {
            instance,
            placement,
            batches: vec![],
            ops: vec![],
            acks: vec![],
            history: vec![],
            review: None,
            pending: None,
            max_batches: 16384,
        })
    }
    pub(super) fn display(&self) -> &Performer {
        self.review.as_ref().unwrap_or(&self.instance)
    }
    fn advance(&mut self, dt: u64, ops: &[Op]) -> Result<Option<Event>, Error> {
        if self.batches.len() >= self.max_batches
            || ops.len() > 16384 - self.ops.len()
            || self.history.len() + MAX_NOTICES > 65536
        {
            return Err(Error::Invalid("记录已满，请回看或重新试演".into()));
        }
        let start = self.instance.status().time;
        let frame = self.instance.advance_with_pose(dt, ops, self.placement)?;
        let begin = self.ops.len();
        self.ops.extend_from_slice(ops);
        self.acks.extend_from_slice(frame.acks);
        self.history.extend_from_slice(frame.cues);
        self.batches.push(Batch {
            start,
            end: start + dt,
            ops: begin..self.ops.len(),
        });
        Ok(frame.cues.last().map(|c| c.event))
    }
    fn request(&mut self, target: u64) -> Result<(), Error> {
        if target > self.instance.status().time {
            return Err(Error::Invalid("超出已记录时刻".into()));
        }
        let mut instance = Performer::new(self.instance.character().clone(), 1)?;
        instance.inspect_slots();
        instance.evaluate(self.placement)?;
        self.pending = Some(Replay {
            instance,
            next: 0,
            target,
        });
        Ok(())
    }
    fn pump(&mut self, limit: usize) -> Result<bool, Error> {
        let Some(mut r) = self.pending.take() else {
            return Ok(true);
        };
        let mut left = limit;
        while let Some(b) = self.batches.get(r.next) {
            if b.start > r.target {
                break;
            }
            if left == 0 {
                self.pending = Some(r);
                return Ok(false);
            }
            let ops = &self.ops[b.ops.clone()];
            let count = ops.partition_point(|o| o.at <= r.target);
            r.instance.rehearse_with_pose(
                b.end.min(r.target) - b.start,
                &ops[..count],
                self.placement,
            )?;
            r.next += 1;
            left -= 1;
            if b.end > r.target {
                break;
            }
        }
        self.review = Some(r.instance);
        Ok(true)
    }
}

impl Preview {
    /// 从时间零开始一次独立试演（UC-22、23）。
    /// # Errors
    /// 缺少交互或无法显示初态。
    pub fn begin(&mut self) -> Result<(), Error> {
        self.live = Some(Live::new(self.character.clone(), placement(self.mirror))?);
        self.playing = true;
        self.last = None;
        Ok(())
    }
    /// 退出试演，恢复检查位置（UC-22）。
    pub fn leave(&mut self) {
        self.live = None;
        self.playing = false;
        self.last = None;
    }
    /// 暂停后不接收点击（UC-22、40）。
    pub fn pause(&mut self) {
        self.playing = false;
    }
    /// 正播。片段自然停止后重新播放（UC-22）。
    pub fn play(&mut self) {
        if !self.reviewing() {
            if self.live.is_none() && !self.clip().looping && self.position == self.clip().duration
            {
                self.player = None;
                self.restart = true;
            }
            self.playing = true;
        }
    }
    /// 显示实例的状态，片段检查时为空（UC-22）。
    #[must_use]
    pub fn status(&self) -> Option<Status> {
        self.live.as_ref().map(|l| l.display().status())
    }
    /// 现场已提交的最后时刻（UC-22）。
    #[must_use]
    pub fn end(&self) -> u64 {
        self.live.as_ref().map_or(0, |l| l.instance.status().time)
    }
    /// 现场有序通知，step 与片内序号区分同刻事件（UC-23）。
    #[must_use]
    pub fn history(&self) -> &[Cue] {
        self.live.as_ref().map_or(&[], |l| &l.history)
    }
    /// 所有控制的现场回执，含被忽略项（UC-23）。
    #[must_use]
    pub fn receipts(&self) -> &[Ack] {
        self.live.as_ref().map_or(&[], |l| &l.acks)
    }
    /// 显示上次真实提示（UC-23）。
    #[must_use]
    pub fn last(&self) -> Option<Event> {
        self.last
    }
    /// 当前是否运行时钟（UC-22）。
    #[must_use]
    pub fn playing(&self) -> bool {
        self.playing
    }
    /// 回看或正在定位（UC-22）。
    #[must_use]
    pub fn reviewing(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|l| l.review.is_some() || l.pending.is_some())
    }
    /// 现场保持暂停，放弃未完成的定位（UC-22）。
    pub fn return_live(&mut self) {
        if let Some(l) = &mut self.live {
            l.pending = None;
            l.review = None;
        }
        self.pause();
    }
    /// 替换未完成的定位请求，旧画面保留到新结果完整（UC-22）。
    /// # Errors
    /// 没有试演记录或目标越界。
    pub fn request(&mut self, target: u64) -> Result<(), Error> {
        self.pause();
        self.live
            .as_mut()
            .ok_or_else(|| Error::Invalid("请先试演".into()))?
            .request(target)
    }
    /// 分段重演。全部完成后返回 true（UC-22）。
    /// # Errors
    /// 重演失败保留最后有效姿态。
    pub fn pump(&mut self) -> Result<bool, Error> {
        self.live.as_mut().map_or(Ok(true), |l| l.pump(128))
    }
    #[cfg(test)]
    pub(super) fn review(&mut self, target: u64) -> Result<(), Error> {
        self.request(target)?;
        while !self.pump()? {}
        Ok(())
    }
    /// 外帧一次提交。失败暂停，忽略暂停和回看期间的输入（UC-22、23）。
    /// # Errors
    /// 非法控制、姿态或预算错误。
    pub fn advance(&mut self, dt: u64, ops: &[Op]) -> Result<(), Error> {
        if !self.playing {
            return Ok(());
        }
        let result = if let Some(l) = &mut self.live {
            l.advance(dt, ops)
        } else {
            self.step_clip(dt)
        };
        match result {
            Ok(e) => {
                if e.is_some() {
                    self.last = e;
                }
                Ok(())
            }
            Err(e) => {
                self.pause();
                Err(e)
            }
        }
    }
    /// 当前展示的属性来源（UC-22、24）。
    #[must_use]
    pub fn source(&self, prop: trellia_animation::Property) -> String {
        if let Some(l) = &self.live {
            l.display().source(prop)
        } else if self.character.writes(self.clip().id, self.position, prop) {
            self.clip().name.clone()
        } else {
            "静止值".into()
        }
    }
    fn step_clip(&mut self, dt: u64) -> Result<Option<Event>, Error> {
        let mut pending;
        let player = if let Some(p) = &mut self.player {
            p
        } else {
            pending = Player::with_clip(self.character.clone(), self.clip().id)?;
            pending.inspect_slots();
            if !self.restart {
                pending.seek(self.position)?;
            }
            let notices = pending.advance_with_pose(dt, placement(self.mirror))?;
            let event = notices.last().map(|n| n.event);
            let position = pending.position();
            self.player = Some(pending);
            self.restart = false;
            self.commit_clip(position);
            return Ok(event);
        };
        let event = player
            .advance_with_pose(dt, placement(self.mirror))?
            .last()
            .map(|n| n.event);
        let position = player.position();
        self.commit_clip(position);
        Ok(event)
    }
    fn commit_clip(&mut self, at: u32) {
        self.position = at;
        if !self.clip().looping && self.position == self.clip().duration {
            self.pause();
        }
    }
}
