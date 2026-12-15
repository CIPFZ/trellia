//! 《雾里的回信》的固定对白与预设选项（L1、L2 分支表）。
//!
//! 只是演示宿主：核对代次和选项资格，交付下一等待点。不是剧情运行时，不做存档与回溯。

use super::reader::{Choice, Choices, Delivery, Intent, IntentKind, Line};

/// 对白表：标识、说话人、正文。
const LINES: [(&str, Option<&str>, &str); 6] = [
    (
        "S1",
        Some("小狐狸"),
        "小狐狸问：“是先留下点盏灯，还是趁雾还浅，赶到渡口？”",
    ),
    ("S2", None, "你擦亮了灯罩。雾里多了一颗很低的星星。"),
    ("S3", None, "你把信藏进衣襟，踩着湿漉漉的木板跑到渡口。"),
    ("S4", None, "河对岸，有人轻轻摇了一下铃。"),
    (
        "S5",
        None,
        "你举起灯。对岸也亮了一盏，信纸上慢慢浮出两个字——“收到”。",
    ),
    (
        "S6",
        None,
        "你把信装进瓶子。小狐狸沿着岸边跑，一直送到它变成水面上的一个小点。",
    ),
];

/// 全部固定文案，供字体验证。
pub(crate) fn script_text() -> String {
    let mut s = String::from("旁白");
    for (_, speaker, text) in LINES {
        s.extend(speaker);
        s.push_str(text);
    }
    for label in ["留下点灯", "先去渡口", "举灯回信", "放出漂流瓶"] {
        s.push_str(label);
    }
    s
}

/// 当前等待点。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wait {
    Line(usize),
    Choice(&'static str),
    End(&'static str),
}

/// 历史记录的一条。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    /// 稳定记录序号。
    pub id: u64,
    /// 说话人，`None` 为旁白或读者选择。
    pub speaker: Option<&'static str>,
    /// 正文。
    pub text: String,
}

/// 演示宿主的状态。变量、历史和已提交位置归应用（K3“哪一层保存什么”）。
#[derive(Debug)]
pub(crate) struct Story {
    wait: Wait,
    lit: bool,
    visit: u64,
    last_seq: u64,
    history: Vec<Entry>,
    outbox: Vec<Delivery>,
    /// 接受的意图数。
    pub accepted: u32,
    /// 因代次、序号或资格被拒绝的意图数。
    pub rejected: u32,
    /// 走过的对白标识，用于核对路径。
    pub path: Vec<&'static str>,
}

impl Story {
    /// 从 S1 开始。
    pub fn new() -> Self {
        let mut story = Self {
            wait: Wait::Line(0),
            lit: false,
            visit: 0,
            last_seq: 0,
            history: Vec::new(),
            outbox: Vec::new(),
            accepted: 0,
            rejected: 0,
            path: Vec::new(),
        };
        story.enter(Wait::Line(0));
        story
    }

    /// 重新开篇，访问代次继续递增，旧意图一律过期。
    pub fn restart(&mut self) {
        self.lit = false;
        self.path.clear();
        self.enter(Wait::Line(0));
    }

    /// 点灯状态。
    #[cfg(test)]
    pub fn lit(&self) -> bool {
        self.lit
    }

    /// 已到达的结局。
    pub fn ending(&self) -> Option<&'static str> {
        match self.wait {
            Wait::End(ending) => Some(ending),
            _ => None,
        }
    }

    /// 历史记录。
    pub fn history(&self) -> &[Entry] {
        &self.history
    }

    /// 追加历史（长历史测量用）。
    #[cfg(test)]
    pub fn push_history(&mut self, speaker: Option<&'static str>, text: String) {
        let id = self.history.len() as u64;
        self.history.push(Entry { id, speaker, text });
    }

    /// 取走待交付内容。
    pub fn take_outbox(&mut self) -> Vec<Delivery> {
        std::mem::take(&mut self.outbox)
    }

    fn options(&self, point: &'static str) -> Vec<Choice> {
        match point {
            "C1" => vec![
                Choice {
                    id: "light",
                    label: "留下点灯",
                },
                Choice {
                    id: "leave",
                    label: "先去渡口",
                },
            ],
            _ => {
                let mut v = Vec::new();
                if self.lit {
                    v.push(Choice {
                        id: "signal",
                        label: "举灯回信",
                    });
                }
                v.push(Choice {
                    id: "bottle",
                    label: "放出漂流瓶",
                });
                v
            }
        }
    }

    fn enter(&mut self, wait: Wait) {
        self.visit += 1;
        self.wait = wait;
        let delivery = match wait {
            Wait::Line(i) => {
                let (id, speaker, text) = LINES[i];
                self.path.push(id);
                self.history.push(Entry {
                    id: self.history.len() as u64,
                    speaker,
                    text: text.to_owned(),
                });
                Delivery::Line(Line {
                    id,
                    visit: self.visit,
                    speaker,
                    text: text.to_owned(),
                    leads_to_choice: matches!(i, 0 | 3),
                })
            }
            Wait::Choice(point) => Delivery::Choices(Choices {
                id: point,
                visit: self.visit,
                options: self.options(point),
            }),
            Wait::End(ending) => Delivery::Ended { ending },
        };
        self.outbox.push(delivery);
    }

    /// 处理一条意图。过期、重复和非法选择都不改变变量、历史或位置。
    pub fn handle(&mut self, intent: &Intent) {
        if intent.visit != self.visit || intent.seq <= self.last_seq {
            self.rejected += 1;
            return;
        }
        let next = match (self.wait, &intent.kind) {
            (Wait::Line(i), IntentKind::Advance) if LINES[i].0 == intent.point => match i {
                0 => Wait::Choice("C1"),
                1 | 2 => Wait::Line(3),
                3 => Wait::Choice("C2"),
                4 => Wait::End("E1"),
                _ => Wait::End("E2"),
            },
            (Wait::Choice(point), IntentKind::Choose(option)) if point == intent.point => {
                let Some(choice) = self.options(point).into_iter().find(|c| c.id == *option) else {
                    self.rejected += 1;
                    self.outbox.push(Delivery::Rejected { visit: self.visit });
                    return;
                };
                self.history.push(Entry {
                    id: self.history.len() as u64,
                    speaker: None,
                    text: format!("▶ {}", choice.label),
                });
                match choice.id {
                    "light" => {
                        self.lit = true;
                        Wait::Line(1)
                    }
                    "leave" => {
                        self.lit = false;
                        Wait::Line(2)
                    }
                    "signal" => Wait::Line(4),
                    _ => Wait::Line(5),
                }
            }
            _ => {
                self.rejected += 1;
                return;
            }
        };
        self.last_seq = intent.seq;
        self.accepted += 1;
        self.enter(next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn advance(s: &mut Story, seq: u64) {
        let Some(Delivery::Line(line)) = s.take_outbox().pop() else {
            panic!("应为对白");
        };
        s.handle(&Intent {
            point: line.id,
            visit: line.visit,
            seq,
            kind: IntentKind::Advance,
        });
    }

    fn choose(s: &mut Story, option: &'static str, seq: u64) -> Vec<&'static str> {
        let Some(Delivery::Choices(c)) = s.take_outbox().pop() else {
            panic!("应为选项");
        };
        let visible = c.options.iter().map(|o| o.id).collect();
        s.handle(&Intent {
            point: c.id,
            visit: c.visit,
            seq,
            kind: IntentKind::Choose(option),
        });
        visible
    }

    #[test]
    fn l2_branch_table() {
        for (first, second, path, c2, ending) in [
            (
                "light",
                "signal",
                vec!["S1", "S2", "S4", "S5"],
                vec!["signal", "bottle"],
                Some("E1"),
            ),
            (
                "light",
                "bottle",
                vec!["S1", "S2", "S4", "S6"],
                vec!["signal", "bottle"],
                Some("E2"),
            ),
            (
                "leave",
                "bottle",
                vec!["S1", "S3", "S4", "S6"],
                vec!["bottle"],
                Some("E2"),
            ),
            (
                "leave",
                "signal",
                vec!["S1", "S3", "S4"],
                vec!["bottle"],
                None,
            ),
        ] {
            let mut s = Story::new();
            advance(&mut s, 1);
            choose(&mut s, first, 2);
            advance(&mut s, 3);
            advance(&mut s, 4);
            assert_eq!(choose(&mut s, second, 5), c2);
            match ending {
                Some(e) => {
                    advance(&mut s, 6);
                    assert_eq!(s.take_outbox(), [Delivery::Ended { ending: e }]);
                }
                None => {
                    assert_eq!(s.take_outbox(), [Delivery::Rejected { visit: s.visit }]);
                    assert!(!s.lit());
                    assert_eq!(s.wait, Wait::Choice("C2"));
                }
            }
            assert_eq!(s.path, path);
        }
    }

    #[test]
    fn stale_duplicate_and_foreign_intents_change_nothing() {
        let mut s = Story::new();
        let Some(Delivery::Line(line)) = s.take_outbox().pop() else {
            panic!();
        };
        let intent = Intent {
            point: line.id,
            visit: line.visit,
            seq: 1,
            kind: IntentKind::Advance,
        };
        s.handle(&intent);
        let history = s.history().len();
        s.handle(&intent);
        s.handle(&Intent {
            visit: line.visit + 1,
            seq: 9,
            point: "S9",
            kind: IntentKind::Advance,
        });
        assert_eq!((s.accepted, s.rejected), (1, 2));
        assert_eq!(s.history().len(), history);
        assert_eq!(s.take_outbox().len(), 1);
    }
}
