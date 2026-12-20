//! UC-88 外部调用示例。只保存合成世界，冷启仅恢复状态。
#![forbid(unsafe_code)]

use std::{
    io::{self, Write},
    path::Path,
    process::ExitCode,
};
use trellia_storage::{
    Cleanup, Directory, Fault, LockMode, Name, Object, Plan, Publication, Reason, Record,
};

const LOCK: &str = "state.lock";
const GENERATIONS: usize = 3;
const MAX_BYTES: usize = 128;
const USAGE: &str = "noval-sample load DIR | save DIR event|none [wait|hold]";

type Result<T> = std::result::Result<T, String>;

fn fault(e: Fault) -> String {
    match e.reason {
        Reason::Limit => format!("Capacity {e:?}"),
        Reason::Changed | Reason::Missing => format!("Conflict {e:?}"),
        _ => format!("{e:?}"),
    }
}

// 每代只生成两种合成世界。事件快照只保留已经支付的时刻。
#[derive(PartialEq)]
struct World {
    generation: usize,
    tick: usize,
    coins: usize,
    paid_at: Option<usize>,
}

impl World {
    fn sample(n: usize, event: bool) -> Self {
        let tick = n * 10;
        Self {
            generation: n,
            tick,
            coins: 40 + n,
            paid_at: event.then_some(tick),
        }
    }

    fn encode(&self) -> String {
        let event = match self.paid_at {
            Some(tick) => format!("grove-v1:{tick}:gift-paid"),
            None => "-".to_owned(),
        };
        format!(
            "v1 {} grove-v1 {} {} {event}\n",
            self.generation, self.tick, self.coins
        )
    }

    fn decode(n: usize, bytes: &[u8]) -> Result<Self> {
        let line = std::str::from_utf8(bytes).map_err(|_| "Corrupt")?;
        let fields: Vec<_> = line.trim_end().split(' ').collect();
        if fields
            .first()
            .is_some_and(|v| v.starts_with('v') && *v != "v1")
        {
            return Err("UnknownVersion".into());
        }
        let ["v1", generation, chapter, tick, coins, event] = fields.as_slice() else {
            return Err("Corrupt".into());
        };
        if *chapter != "grove-v1" {
            return Err("ChapterMismatch".into());
        }
        let tick = tick.parse().map_err(|_| "Corrupt")?;
        let paid_at = match *event {
            "-" => None,
            value if value == format!("grove-v1:{tick}:gift-paid") => Some(tick),
            _ => return Err("EventMismatch".into()),
        };
        let world = Self {
            generation: generation.parse().map_err(|_| "Corrupt")?,
            tick,
            coins: coins.parse().map_err(|_| "Corrupt")?,
            paid_at,
        };
        if world != Self::sample(n, paid_at.is_some()) || bytes != world.encode().as_bytes() {
            return Err("Corrupt".into());
        }
        Ok(world)
    }
}

struct View {
    lock: Option<Object>,
    records: Vec<Record>,
    latest: Option<World>,
}

fn observe(dir: &Directory) -> Result<View> {
    let mut names = dir.list(GENERATIONS + 1).map_err(fault)?;
    names.sort();
    let lock = if names.last().is_some_and(|s| s == LOCK) {
        names.pop();
        let file = dir
            .inspect(&Name::parse(LOCK).map_err(fault)?)
            .map_err(fault)?;
        if !file.is_empty() || file.links().map_err(fault)? != 1 {
            return Err("InvalidLock".into());
        }
        Some(file)
    } else if names.is_empty() {
        None
    } else {
        return Err("InvalidLayout".into());
    };
    let mut records = Vec::new();
    let mut latest = None;
    for (i, name) in names.iter().enumerate() {
        let n = i + 1;
        let expected = format!("g{n}.txt");
        if name.to_str() != Some(&expected) {
            return Err("InvalidLayout".into());
        }
        let record = dir
            .read(&Name::parse(&expected).map_err(fault)?, MAX_BYTES)
            .map_err(fault)?;
        if record.object().links().map_err(fault)? != 1 {
            return Err("InvalidLayout".into());
        }
        latest = Some(World::decode(n, record.bytes())?);
        records.push(record);
    }
    Ok(View {
        lock,
        records,
        latest,
    })
}

fn barrier(message: &str, n: usize) -> Result<()> {
    let mut line = String::new();
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{message} {n}")
        .and_then(|_| stdout.flush())
        .and_then(|_| io::stdin().read_line(&mut line))
        .map_err(|_| "Cancelled")?;
    if line != "go\n" {
        return Err("Cancelled".into());
    }
    Ok(())
}

fn save(dir: &Directory, event: bool, stage: &str) -> Result<()> {
    let old = observe(dir)?;
    let count = old.records.len();
    if count == GENERATIONS {
        return Err("Capacity".into());
    }
    let n = count + 1;
    let bytes = World::sample(n, event).encode();
    let target = format!("g{n}.txt");
    let plan = Plan::new(
        Name::parse("state.tmp").map_err(fault)?,
        Name::parse(&target).map_err(fault)?,
        bytes.as_bytes().to_vec(),
        MAX_BYTES,
    )
    .map_err(fault)?;
    if stage == "wait" {
        barrier("OBSERVED", count)?;
    }

    let mode = if old.lock.is_some() {
        LockMode::Existing
    } else {
        LockMode::OpenOrCreate
    };
    let mut lease = dir
        .try_lock(&Name::parse(LOCK).map_err(fault)?, mode)
        .map_err(fault)?;
    let result = (|| {
        if stage == "hold" {
            barrier("LOCKED", count)?;
        }
        let now = observe(lease.directory())?;
        let lock = now.lock.as_ref().ok_or("Conflict")?;
        if old
            .lock
            .as_ref()
            .is_some_and(|prior| !prior.same_file(lock))
            || now.records.len() != count
            || old
                .records
                .iter()
                .zip(&now.records)
                .any(|(a, b)| !a.object().same_file(b.object()) || a.bytes() != b.bytes())
        {
            return Err("Conflict".into());
        }
        lease.check().map_err(fault)?;
        match lease.put_new(plan) {
            Ok(receipt) => {
                println!("Confirmed {target} cleanup={:?}", receipt.cleanup);
                if receipt.cleanup != Cleanup::Removed {
                    eprintln!("MaintenanceRequired stop-writing");
                }
                Ok(())
            }
            Err(e) => {
                if e.publication == Publication::Unconfirmed {
                    eprintln!("Unconfirmed stop-writing target={target} plan={bytes:?}");
                }
                Err(format!("{target} {e:?} temp_created={}", e.temp_created))
            }
        }
    })();
    if let Err(e) = lease.release() {
        eprintln!("MaintenanceRequired stop-writing {e:?}");
    }
    result
}

fn run() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [action, root] if action == "load" => {
            let dir = Directory::open(Path::new(root)).map_err(fault)?;
            if dir.list(GENERATIONS + 1).map_err(fault)?.is_empty() {
                return Err("Empty".into());
            }
            let lease = dir
                .try_lock(&Name::parse(LOCK).map_err(fault)?, LockMode::Existing)
                .map_err(fault)?;
            let view = observe(lease.directory()).and_then(|view| {
                lease.check().map_err(fault)?;
                view.latest.ok_or_else(|| "Empty".into())
            });
            lease.release().map_err(fault)?;
            println!("{}effects=0", view?.encode());
            Ok(())
        }
        [action, root, choice, extra @ ..]
            if action == "save" && (choice == "event" || choice == "none") =>
        {
            let stage = match extra {
                [] => "",
                [s] if s == "wait" => "wait",
                [s] if s == "hold" => "hold",
                _ => return Err(USAGE.into()),
            };
            let dir = Directory::open(Path::new(root)).map_err(fault)?;
            save(&dir, choice == "event", stage)
        }
        _ => Err(USAGE.into()),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
