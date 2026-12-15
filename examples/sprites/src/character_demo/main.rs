//! ADR-030。两个实例独立控制同一个挥手片段，标记仅用于显示。
#![forbid(unsafe_code)]
use trellia::{egui, prelude::*};
use trellia_animation::{Affine2, Player};

#[cfg(test)]
mod tests;

#[path = "../affine_demo/art.rs"]
mod art;
mod capture;
mod rig;
const SIZE: Vec2 = Vec2::new(960., 560.);
const BASE: f32 = 366.;
const PAPER: u32 = 0xfff3d9;
const MINT: u32 = 0x58e8c4;

struct Actor {
    player: Player,
    mirror: bool,
    back: bool,
    hand: Option<u32>,
    log: String,
}
impl Actor {
    fn new(player: Player, mirror: bool) -> Self {
        Self {
            player,
            mirror,
            back: false,
            hand: None,
            log: String::new(),
        }
    }
    fn controls(
        &mut self,
        [pause, hand, mirror, depth, reverse, restart, left, right]: [bool; 8],
    ) -> bool {
        if pause {
            self.player.paused ^= true;
        }
        if hand {
            self.hand = match self.hand {
                None => Some(rig::FIST),
                Some(rig::FIST) => Some(rig::OPEN),
                _ => None,
            };
            self.player.set_attachment(rig::HAND, self.hand).unwrap();
        }
        if mirror {
            self.mirror ^= true;
        }
        if depth {
            self.back ^= true;
            self.player
                .set_order(self.back.then_some(&rig::BACK))
                .unwrap();
        }
        if reverse {
            self.player.reverse ^= true;
        }
        if restart {
            self.player.restart();
            self.log.clear();
        }
        if left || right {
            let offset = if left { 5400 } else { 1800 };
            self.player
                .seek((self.player.position() + offset) % 7200)
                .unwrap();
            return true;
        }
        false
    }
    fn tick(&mut self, dt: u64) {
        for n in self.player.advance(dt).expect("每帧固定步数有界") {
            if let trellia_animation::Event::Marker(id) = n.event {
                if self.log.len() == 12 {
                    self.log.remove(0);
                }
                self.log.push(['A', 'B', 'C'][id as usize]);
            }
        }
    }
}
struct Duo {
    actors: [Actor; 2],
    active: usize,
    sheet: Handle<Image>,
}

fn demo() -> App {
    let c = rig::shared();
    let mut a = Actor::new(Player::new(c.clone()), false);
    let mut b = Actor::new(Player::new(c), true);
    a.player.set_speed(1, 2).unwrap();
    b.player.set_speed(1, 3).unwrap();
    b.player.seek(3600).unwrap();
    let mut app = App::new();
    let mut images = Assets::default();
    let sheet = images.add(rig::atlas());
    app.add_plugin(GfxPlugin::new(SIZE))
        .insert_resource(images)
        .insert_resource(Duo {
            actors: [a, b],
            active: 0,
            sheet,
        })
        .add_system(Stage::Update, advance)
        .add_system(Stage::Render, draw);
    app
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = demo();
    if std::env::args().any(|s| s == "--capture") {
        capture::enable(&mut app)?;
    }
    trellia::run_egui(
        app,
        trellia::RunConfig {
            title: "Trellia  /  Wave duet".into(),
            logical_size: SIZE,
            initial_window_px: (960, 560),
            ..Default::default()
        },
    )?;
    Ok(())
}

fn advance(w: &mut World) {
    if w.resources.contains::<capture::Capture>() {
        return;
    }
    let dt = u64::from(w.resources.expect::<Time>().ticks_this_frame) * 120;
    let input = w.resources.expect::<Input>();
    let select = [Key::Digit1, Key::Digit2]
        .into_iter()
        .position(|key| input.key_just_pressed(key));
    let keys = [
        Key::Space,
        Key::Digit3,
        Key::Digit4,
        Key::Digit5,
        Key::Digit6,
        Key::Digit0,
        Key::ArrowLeft,
        Key::ArrowRight,
    ]
    .map(|k| input.key_just_pressed(k));
    let d = w.resources.expect_mut::<Duo>();
    if let Some(i) = select {
        d.active = i;
    }
    for (i, a) in d.actors.iter_mut().enumerate() {
        if i == d.active && a.controls(keys) {
            continue;
        }
        a.tick(dt);
    }
}

fn draw(w: &mut World) {
    let mut list = std::mem::take(w.resources.expect_mut::<DrawList>());
    let d = w.resources.expect_mut::<Duo>();
    let mint = Color::from_hex(MINT);
    let paper = Color::from_hex(PAPER);
    let dim = Color::from_hex(0xa4bad1);
    list.rect(
        Layer::BACKGROUND,
        Rect::from_min_size(Vec2::ZERO, SIZE),
        Color::from_hex(0x0c1626),
    );
    list.text(Layer::OVERLAY, Vec2::new(32., 22.), "Wave duet", 28., paper);
    list.text(
        Layer::OVERLAY,
        Vec2::new(674., 30.),
        "TRELLIA    /    CHARACTER   02",
        15.,
        mint,
    );
    for (i, a) in d.actors.iter_mut().enumerate() {
        let x = 32. + i as f32 * 456.;
        let accent = if i == d.active { mint } else { dim };
        let panel = |y, h| Rect::from_min_size(Vec2::new(x, y), Vec2::new(440., h));
        list.rect(
            Layer::BACKGROUND,
            panel(76., 394.),
            Color::from_hex(if i == d.active { 0x193246 } else { 0x172739 }),
        );
        list.rect(Layer::BACKGROUND, panel(76., 3.), accent);
        let name = if i == 0 {
            "1    /    Pip"
        } else {
            "2    /    Dot"
        };
        let mode = match a.hand {
            None => "auto",
            Some(rig::OPEN) => "open",
            _ => "fist",
        };
        let side = if a.back { "back" } else { "front" };
        let dir = if a.player.reverse { "rev" } else { "fwd" };
        let status = if a.player.paused { "hold" } else { "play" };
        let at = a.player.position();
        list.text(Layer::OVERLAY, Vec2::new(x + 18., 92.), name, 19., accent);
        list.text(
            Layer::OVERLAY,
            Vec2::new(x + 196., 94.),
            format!("{status}  /  {dir}     {mode}  /  {side}"),
            15.,
            dim,
        );
        let sign = if a.mirror { -1. } else { 1. };
        let root = Vec2::new(x + 220., BASE);
        list.rect(
            Layer::BACKGROUND,
            Rect::from_center_size(root, Vec2::new(156., 4.)),
            Color::from_hex(0x0d1d2c),
        );
        let placement = Affine2::from_scale_angle_translation(Vec2::new(sign, 1.) * 1.04, 0., root);
        let tint = if i == 0 {
            Color::WHITE
        } else {
            Color::from_hex(0xaaccff)
        };
        for p in a.player.evaluate(placement).unwrap().parts() {
            list.affine(
                Layer::WORLD,
                BASE,
                d.sheet,
                rig::tile(p.attachment),
                AffineQuad {
                    origin: p.origin,
                    u: p.u,
                    v: p.v,
                },
                tint.with_alpha(p.opacity),
            );
        }
        let start = Vec2::new(x + 20., 390.);
        let bar = |width| Rect::from_min_size(start, Vec2::new(width, 4.));
        list.rect(Layer::OVERLAY, bar(400.), Color::from_hex(0x39556d));
        list.rect(Layer::OVERLAY, bar(at as f32 / 18.), accent);
        for dx in [0., 100., 300.] {
            list.circle(Layer::OVERLAY, start + Vec2::new(dx, 2.), 4., paper);
        }
        list.text(
            Layer::OVERLAY,
            Vec2::new(x + 18., 408.),
            format!("{at:04}  /  7200     loop  {}", a.player.cycle()),
            16.,
            paper,
        );
        list.text(
            Layer::OVERLAY,
            Vec2::new(x + 18., 435.),
            format!("Markers     {}", a.log),
            15.,
            accent,
        );
    }
    list.text(Layer::OVERLAY,Vec2::new(36.,488.),"1 / 2    Select          Space    Pause          Left / Right    Seek 15 frames          6    Reverse          0    Restart",16.,paper);
    list.text(Layer::OVERLAY,Vec2::new(36.,520.),"3    Hand          4    Mirror          5    Arm depth                       A    Start          B    Open          C    Close",15.,dim);
    *w.resources.expect_mut::<DrawList>() = list;
}
