//! FTS: a form field's `change` event, which Blitz doesn't have.
//!
//! As a browser tells it: a text field's when it loses the keyboard, and on
//! Enter in a field of one line, if something was typed and it says something
//! else than before; a checkbox's or a radio button's right after its `input`.
//!
//! What a field said before is kept by document, not in the event handlers:
//! there are two of them (`DioxusEventHandler`, `RuntimeEventHandler`), and
//! one page's events can come through both.

use std::cell::RefCell;
use std::collections::HashMap;

use blitz_dom::{BaseDocument, Document};
use blitz_traits::events::{DomEvent, DomEventData};

use crate::NodeId;

/// The text field that has a document's keyboard.
#[derive(Debug, PartialEq, Eq)]
struct Field {
    node: NodeId,
    /// What it said when it was last told of, or got the keyboard.
    before: String,
    /// Typed in since.
    typed: bool,
}

thread_local! {
    static FIELDS: RefCell<HashMap<usize, Field>> = RefCell::new(HashMap::new());
}

/// What the text field `node` says now; none for anything else.
fn text(doc: &BaseDocument, node: NodeId) -> Option<String> {
    let input = doc.get_node(node)?.element_data()?.text_input_data()?;
    Some(input.editor.raw_text().to_string())
}

/// What the page last gave `node` to say.
fn given(doc: &BaseDocument, node: NodeId) -> String {
    let given = doc
        .get_node(node)
        .and_then(|node| node.element_data())
        .and_then(|data| data.attrs.iter().find(|attr| *attr.name.local == *"value"));
    given.map(|attr| attr.value.clone()).unwrap_or_default()
}

fn one_line(doc: &BaseDocument, node: NodeId) -> bool {
    doc.get_node(node)
        .and_then(|node| node.element_data())
        .is_some_and(|data| *data.name.local == *"input")
}

/// Called before `event`'s own listeners: what the field it takes the
/// keyboard from says, if that is a change.
pub(crate) fn before(event: &DomEvent, doc: &dyn Document) -> Option<String> {
    match &event.data {
        DomEventData::Focus(_) => {
            let before = text(&doc.inner(), event.target);
            FIELDS.with_borrow_mut(|fields| match before {
                Some(before) => {
                    let node = event.target;
                    fields.insert(
                        doc.id(),
                        Field {
                            node,
                            before,
                            typed: false,
                        },
                    );
                }
                None => {
                    fields.remove(&doc.id());
                }
            });
            None
        }
        DomEventData::Blur(_) => {
            let field = FIELDS.with_borrow_mut(|fields| fields.remove(&doc.id()))?;
            if field.node != event.target || !field.typed {
                return None;
            }
            text(&doc.inner(), field.node).filter(|now| *now != field.before)
        }
        _ => None,
    }
}

/// Called after `event`'s own listeners, unless they kept it from doing
/// anything: what the field typed in, ticked or entered says, if that is a
/// change to tell now.
pub(crate) fn after(event: &DomEvent, doc: &dyn Document) -> Option<String> {
    let node = event.target;
    match &event.data {
        DomEventData::Input(input) => {
            if text(&doc.inner(), node).is_none() {
                return Some(input.value.clone());
            }
            FIELDS.with_borrow_mut(|fields| {
                match fields.get_mut(&doc.id()).filter(|field| field.node == node) {
                    Some(field) => field.typed = true,
                    // The page gave it the keyboard: no `focus` was told.
                    None => {
                        let before = given(&doc.inner(), node);
                        fields.insert(
                            doc.id(),
                            Field {
                                node,
                                before,
                                typed: true,
                            },
                        );
                    }
                }
            });
            None
        }
        DomEventData::KeyDown(key)
            if !key.is_composing
                && key.key.to_string() == "Enter"
                && one_line(&doc.inner(), node) =>
        {
            let now = text(&doc.inner(), node)?;
            FIELDS.with_borrow_mut(|fields| {
                let field = fields.get_mut(&doc.id())?;
                if field.node != node || !field.typed || field.before == now {
                    return None;
                }
                field.typed = false;
                field.before.clone_from(&now);
                Some(now)
            })
        }
        _ => None,
    }
}
