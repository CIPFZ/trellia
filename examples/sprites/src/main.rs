//! 运行：`cargo run --release --example sprites -- --count 1000`

fn main() {
    let mut count = 10;
    let mut mute = false;
    let mut still = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--mute" {
            mute = true;
        } else if arg == "--still" {
            still = true;
        } else if arg == "--count" {
            match args.next().and_then(|n| n.parse().ok()) {
                Some(n) => count = n,
                None => {
                    eprintln!("用法: sprites [--count N] [--mute] [--still]");
                    std::process::exit(2);
                }
            }
        }
    }
    let cfg = trellia::RunConfig {
        title: format!("sprites | {count} sprites"),
        ..trellia::RunConfig::default()
    };
    let mut app = sprites::build_app(count);
    if mute {
        app.world_mut().resources.remove::<sprites::Sounds>();
    }
    if still {
        app.insert_resource(sprites::StandingStill);
    }
    if let Err(e) = trellia::run_egui(app, cfg) {
        eprintln!("sprites: {e:#}");
        std::process::exit(1);
    }
}
