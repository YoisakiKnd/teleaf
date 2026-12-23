//! Rust-only NSH capability check, independent of TDLib.
use nsh_core::prelude::*;
use nsh_engine::EngineConfig;
use nsh_testing::{Headless, windowed_root};

#[component]
fn History() -> impl IntoElement {
    let prefix = signal(0usize);
    let near_start = signal(false);
    view()
        .flex_1()
        .child(view().on_press(move || prefix.set(20)).child(text(move || {
            if prefix.get() == 0 {
                "Prepend"
            } else {
                "520 rows"
            }
        })))
        .child(text(
            move || if near_start.get() { "Older" } else { "Ready" },
        ))
        .child(
            list(
                move || 500 + prefix.get(),
                move |at| {
                    dynamic(move || {
                        let id = 20 + at.index() - prefix.get();
                        view()
                            .test_id(&format!("row-{id}"))
                            .py_2()
                            .child(text(format!("Record {id}{}", "\nbody".repeat(id % 3))))
                    })
                },
            )
            .key_at(move |i| 20 + i - prefix.get())
            .estimated_item_size(px(52.))
            .flex_1()
            .test_id("history")
            .on_load_more_at_start(move || near_start.set(true)),
        )
}

#[test]
fn measured_rows_keep_anchor_on_prepend() -> Result<(), String> {
    let mut app = Headless::start(EngineConfig::new(windowed_root::<History>())).unwrap();
    app.wait_for("Record 20\nbody\nbody")?;
    app.scroll("history", px(150.))?;
    app.wait_for("Older")?;
    app.settle();
    assert!(app.screen().texts().len() < 100);
    let y = |app: &Headless| {
        app.screen()
            .layout("row-25")
            .unwrap()
            .unwrap()
            .bounds
            .origin
            .y
            .0
    };
    let before = y(&app);
    app.press("Prepend")?;
    app.wait_for("520 rows")?;
    app.settle();
    assert!((before - y(&app)).abs() < 1., "{before} -> {}", y(&app));
    Ok(())
}
