//! New nodes placed several levels below a sibling the same render replaced.

use dioxus::prelude::*;
use dioxus_renderer_oracle::RendererOracle;

#[component]
fn Panel() -> Element {
    rsx! { p { "panel" } }
}

/// `Panel` gives way to nothing, and in the same render content appears after
/// it, deeper than the two levels the diff remembers.
#[test]
fn content_appears_after_a_component_that_gave_way_to_nothing() {
    fn app() -> Element {
        let turned = dioxus::core::generation() % 2 == 1;
        let shown = rsx! {
            {turned.then(|| rsx! { div { "shown" } })}
        };
        rsx! {
            {if turned { rsx! {} } else { rsx! { Panel {} } }}
            {rsx! {
                {rsx! {
                    {shown}
                }}
            }}
        }
    }

    let mut dom = VirtualDom::new(app);
    let mut oracle = RendererOracle::new();
    oracle.rebuild(&mut dom);
    for _ in 0..3 {
        dom.mark_dirty(ScopeId::APP);
        oracle.render(&mut dom);
        oracle.assert_matches_vdom(&dom);
    }
}
