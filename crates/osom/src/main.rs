//! Osom: the Topics window, and the commands that run without it
//! (`osom setup`, `osom pair`, `osom --print`, `osom comment-test`).
#[cfg(not(target_arch = "wasm32"))]
fn main() {
    use margin_ui::prelude::*;
    use osom::{Shell, Start};

    // UIKit can supply its own launch arguments. On iPhone, open the workspace directly.
    #[cfg(not(target_os = "ios"))]
    {
        margin_runtime::restart::answer_build_probe("osom");
        let cli = osom::cli::init();
        if let Some(code) = osom::commands::run(cli) {
            std::process::exit(code);
        }
    }
    fn app() -> Element {
        #[cfg(not(target_os = "ios"))]
        let start = Start::from_cli(osom::cli::current().topics_args());
        #[cfg(target_os = "ios")]
        let start = Start::from_env();
        rsx! { Shell { start } }
    }
    margin_runtime::launch_integrated("Osom", (1320.0, 860.0), app);
}

#[cfg(target_arch = "wasm32")]
fn main() {}
