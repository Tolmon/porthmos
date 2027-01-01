//! The groups and tags of the saved connections that are open, for picking several servers at once.

use std::collections::{BTreeMap, BTreeSet};

use iced::Element;
use iced::widget::row;
use porthmos_core::profiles::ConnectionEntry;
use porthmos_ui::spacing::SM;

use crate::theme::Palette;
use crate::view::button::{Look, text_button};
use crate::view::text_fit::fit;

/// The widest a group or tag may be on its button.
const CELLS: usize = 32;

/// Whether it is a tag, and its name in lower case: a group and a tag of one name stay apart.
pub type Id = (bool, String);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Label {
    pub id: Id,
    /// As first written; a tag starts with `#`.
    pub name: String,
    pub servers: BTreeSet<String>,
}

/// Groups first, then tags. A group holds the servers of the groups inside it too.
pub fn labels(entries: &[ConnectionEntry], open: &[String]) -> Vec<Label> {
    let mut found: BTreeMap<Id, Label> = BTreeMap::new();
    for entry in entries.iter().filter(|entry| open.contains(&entry.name)) {
        let mut add = |tag: bool, name: &str| {
            let id = (tag, name.to_lowercase());
            let shown = if tag { format!("#{name}") } else { name.to_string() };
            let label = found.entry(id.clone()).or_insert_with(|| Label { id, name: shown, servers: BTreeSet::new() });
            label.servers.insert(entry.name.clone());
        };
        if let Some(group) = &entry.group {
            for (end, _) in group.match_indices('/') {
                add(false, &group[..end]);
            }
            add(false, group);
        }
        for tag in &entry.tags {
            add(true, tag);
        }
    }
    found.into_values().collect()
}

/// One button for each, on as many lines as they need.
pub fn buttons<'a, Message: Clone + 'a>(
    labels: &[Label], all: Option<(String, Message)>, chosen: Option<&Id>, press: impl Fn(Id) -> Message,
    palette: &Palette,
) -> Element<'a, Message> {
    let look = |on| if on { Look::Chosen } else { Look::Normal };
    let all = all.map(|(title, message)| text_button(&title, Some(message), look(chosen.is_none()), palette));
    let each = labels.iter().map(|label| {
        let title = fit(&label.name, CELLS);
        text_button(&title, Some(press(label.id.clone())), look(chosen == Some(&label.id)), palette)
    });
    row(all.into_iter().chain(each)).spacing(SM).wrap().into()
}
