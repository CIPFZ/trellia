//! UC-83。按实际构建的库检查门面与固定示例旧调用。
#![forbid(unsafe_code)]

use trellia::prelude::*;

pub fn snapshot<T: Snapshot>(x: T) -> impl trellia::headless::Snapshot {
    x
}

pub fn reverse<T: trellia::headless::Snapshot>(x: T) -> impl Snapshot {
    x
}

#[cfg(probe_story)]
use trellia::story;

#[cfg(probe_story)]
pub fn preflight(chapter: &story::Chapter) -> usize {
    chapter.display_texts().count()
}

#[cfg(probe_dialogue)]
pub fn original() {
    use hello_window::dialogue::{self, DialogueConfig, Field, KeyboardPolicy};

    let _: App = hello_window::build_app();
    let app = dialogue::build_app(DialogueConfig {
        font: None,
        freeze: true,
        keyboard: KeyboardPolicy::Exclusive,
    });
    let _: (Vec<&'static str>, Option<&'static str>) = dialogue::progress(app.world());
    let _: String = dialogue::required_text();
    let _: &Field = app.world().resources.expect::<Field>();
}
