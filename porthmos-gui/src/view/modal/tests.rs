use std::sync::Arc;

use porthmos_core::Event;
use porthmos_core::diff::{DiffKind, DiffLine, DiffOutcome};
use porthmos_core::edit::EditQuestionKind;

use super::{DIALOG_WIDTH, DIFF_WIDTH, overlay, question_width};
use crate::app::Message;
use crate::modal::{DiffPane, Modal};
use crate::testing::Harness;

fn conflict_harness() -> Harness {
    let mut harness = Harness::new();
    harness.feed(Event::EditQuestion { edit_id: 1, name: "a.txt".to_string(), kind: EditQuestionKind::Conflict });
    harness
}

fn changes() -> Arc<DiffOutcome> {
    Arc::new(DiffOutcome::Changes(vec![
        DiffLine { kind: DiffKind::Removed, text: "theirs".to_string() },
        DiffLine { kind: DiffKind::Added, text: "mine".to_string() },
    ]))
}

fn with_reply(result: Option<Result<Arc<DiffOutcome>, porthmos_core::Message>>) -> Harness {
    let mut harness = conflict_harness();
    if let Some(result) = result {
        harness.press(Message::EditShowDiff);
        harness.feed(Event::EditDiff { edit_id: 1, result });
    }
    harness
}

#[test]
fn the_conflict_question_renders_in_every_diff_state() {
    let mut comparing = conflict_harness();
    comparing.press(Message::EditShowDiff);
    let harnesses = [
        conflict_harness(),
        comparing,
        with_reply(Some(Ok(changes()))),
        with_reply(Some(Ok(Arc::new(DiffOutcome::RemoteGone)))),
        with_reply(Some(Err("Comparison failed: a.txt".into()))),
    ];

    for harness in harnesses {
        assert!(overlay(&harness.app).is_some());
    }
}

#[test]
fn the_dialog_is_wider_only_while_a_diff_is_shown() {
    assert_eq!(question_width(&DiffPane::Idle), DIALOG_WIDTH);
    assert_eq!(question_width(&DiffPane::Comparing), DIALOG_WIDTH);
    assert_eq!(question_width(&DiffPane::Ready(changes())), DIFF_WIDTH);
    assert_eq!(question_width(&DiffPane::Failed("x".into())), DIALOG_WIDTH);
}

#[test]
fn show_differences_is_a_real_button_message() {
    let mut harness = conflict_harness();

    harness.press(Message::EditShowDiff);

    assert!(matches!(harness.app.modal(), Some(Modal::EditQuestion { diff: DiffPane::Comparing, .. })));
}

fn properties_harness(entries: &[(&str, bool)]) -> Harness {
    let mut harness = Harness::new();
    let folder = harness.start_folder();
    let entries = entries
        .iter()
        .map(|(name, is_dir)| {
            let mut entry = porthmos_core::Entry::new(
                porthmos_core::VfsPath::default(),
                porthmos_core::Metadata::new(porthmos_core::FileKind::File, 0),
            );
            entry.metadata.kind = if *is_dir { porthmos_core::FileKind::Dir } else { porthmos_core::FileKind::File };
            entry.metadata.size = 10;
            entry.path = folder.join(*name);
            entry.name = name.to_string();
            entry
        })
        .collect();
    harness.feed(Event::Listed { location: porthmos_core::Location::Local, path: folder, entries });
    harness.sent();
    harness
}

fn move_down_and_select(harness: &mut Harness) {
    use iced::keyboard::key::Named;
    for named in [Named::ArrowDown, Named::Space] {
        let key = iced::keyboard::Key::Named(named);
        harness.press(Message::KeyPressed(crate::shortcuts::KeyPress {
            key: key.clone(),
            modified_key: key,
            modifiers: iced::keyboard::Modifiers::empty(),
            text: None,
        }));
    }
}

#[test]
fn the_properties_overlay_builds_for_every_state_and_for_extreme_sizes() {
    let mut harness = properties_harness(&[("a.iso", false), ("b", true), ("bad\u{1b}[31m\nname", false)]);
    for _ in 0..3 {
        move_down_and_select(&mut harness);
    }
    harness.press(Message::ActionRequested(crate::shortcuts::Action::Properties));
    assert!(overlay(&harness.app).is_some());

    harness.press(Message::PropertiesCompute);
    harness.feed(Event::Measured {
        request_id: 1,
        result: Ok(porthmos_core::properties::Measured { bytes: u64::MAX, files: u64::MAX, ..Default::default() }),
    });
    harness.feed(Event::Checksummed {
        request_id: 1,
        path: harness.start_folder().join("a.iso"),
        result: Ok(porthmos_core::properties::Digest { hex: "ab".repeat(32), bytes: 3 }),
    });
    assert!(overlay(&harness.app).is_some());

    harness.press(Message::ModalDeclined);
    assert!(overlay(&harness.app).is_some());
}

#[test]
fn the_properties_overlay_builds_in_a_tiny_window() {
    let mut harness = properties_harness(&[("a.iso", false)]);
    move_down_and_select(&mut harness);
    harness.press(Message::ActionRequested(crate::shortcuts::Action::Properties));
    harness.resize(iced::Size::new(200.0, 120.0));

    assert!(overlay(&harness.app).is_some());
}

#[test]
fn the_snippet_dialogs_keep_their_top_while_they_grow() {
    let draft = Box::new(crate::snippet_form::SnippetDraft::default());
    let form = Modal::Snippet { draft, problem: None };
    assert_eq!(super::vertical_place(Some(&form)), iced::alignment::Vertical::Top);
    assert_eq!(super::vertical_place(None), iced::alignment::Vertical::Center);
}

/// Where each text of the dialog is drawn.
#[derive(Default)]
struct Texts(Vec<(String, iced::Rectangle)>);

impl iced::advanced::widget::Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.0.push((text.to_string(), bounds));
    }
}

type Open<'a> = &'a dyn Fn(&mut Harness);

async fn renderer() -> iced::Renderer {
    use iced::advanced::renderer::Headless;

    <iced::Renderer as Headless>::new(porthmos_ui::SANS, iced::Pixels(13.0), Some("tiny-skia")).await.unwrap()
}

/// Where `word` is drawn in the dialog that `open` brings up in a window of this height.
fn drawn(renderer: &mut iced::Renderer, height: f32, open: impl Fn(&mut Harness), word: &str) -> iced::Rectangle {
    use iced_runtime::user_interface::{Cache, UserInterface};

    let window = iced::Size::new(640.0, height);
    let mut harness = Harness::new();
    harness.resize(window);
    open(&mut harness);
    let dialog = overlay(&harness.app).expect("the dialog is open");
    let mut ui = UserInterface::build(dialog, window, Cache::new(), renderer);
    let mut texts = Texts::default();
    ui.operate(renderer, &mut texts);
    texts.0.iter().find(|(text, _)| text == word).expect("drawn").1
}

#[tokio::test]
async fn a_dialog_taller_than_the_window_leaves_its_buttons_on_screen() {
    use crate::features::{FeatureMessage, ca};

    let mut renderer = renderer().await;
    let certificate = |harness: &mut Harness| {
        harness.press(Message::Feature(FeatureMessage::Certificates(ca::Message::Open(ca::form::Kind::Create))));
    };
    let snippet = |harness: &mut Harness| {
        harness.press(Message::SnippetFormRequested(None));
    };
    let cases: [Open; 2] = [&certificate, &snippet];
    for open in cases {
        let roomy = drawn(&mut renderer, 2000.0, open, "Create");
        let low = drawn(&mut renderer, 220.0, open, "Create");
        assert_eq!(low.height, roomy.height, "the button's word is squeezed");
        assert!(low.y + low.height <= 220.0 - crate::view::spacing::LG, "{low:?}");
    }
}

#[tokio::test]
async fn a_field_focused_below_the_fold_is_scrolled_into_view() {
    use iced::advanced::widget::Operation;
    use iced::advanced::widget::operation::{Outcome, focusable};
    use iced_runtime::user_interface::{Cache, UserInterface};

    use crate::app::reveal::Reveal;

    let mut renderer = renderer().await;
    let window = iced::Size::new(640.0, 260.0);
    let mut harness = Harness::new();
    harness.resize(window);
    harness.press(Message::SnippetFormRequested(None));
    let dialog = overlay(&harness.app).expect("the dialog is open");
    let mut ui = UserInterface::build(dialog, window, Cache::new(), &mut renderer);
    // The last field: the command.
    for _ in 0..5 {
        let mut next: Box<dyn Operation<()>> = Box::new(focusable::focus_next::<()>());
        loop {
            ui.operate(&renderer, &mut iced::advanced::widget::operation::black_box(next.as_mut()));
            match next.finish() {
                Outcome::Chain(then) => next = then,
                Outcome::None | Outcome::Some(()) => break,
            }
        }
    }
    let look = |ui: &mut UserInterface<'_, Message, iced::Theme, iced::Renderer>, renderer: &iced::Renderer| {
        let mut reveal = Reveal { scroller: crate::app::App::dialog_body_id(), view: None, focused: None };
        ui.operate(renderer, &mut iced::advanced::widget::operation::black_box::<(), ()>(&mut reveal));
        reveal
    };
    let shows = |reveal: &Reveal| {
        let ((frame, content, scrolled), field) = (reveal.view.unwrap(), reveal.focused.unwrap());
        let top = field.y - content.y - scrolled.y;
        top >= 0.0 && top + field.height <= frame.height
    };

    let reveal = look(&mut ui, &renderer);
    assert!(!shows(&reveal), "the window is too tall for this test");
    if let Outcome::Chain(mut then) = Operation::<()>::finish(&reveal) {
        ui.operate(&renderer, &mut iced::advanced::widget::operation::black_box(then.as_mut()));
    }

    assert!(shows(&look(&mut ui, &renderer)));
}

#[tokio::test]
async fn a_long_title_wraps_and_no_button_is_squeezed_out() {
    let mut renderer = renderer().await;
    let name = "quarterly-infrastructure-report-final-revised-version.tar.gz";
    let open = |harness: &mut Harness| {
        harness.feed(Event::EditQuestion { edit_id: 1, name: name.to_string(), kind: EditQuestionKind::Conflict });
    };
    let title = crate::modal::edit_question_title(name, EditQuestionKind::Conflict);

    let heading = drawn(&mut renderer, 420.0, open, &title);
    let cancel = drawn(&mut renderer, 420.0, open, "Cancel");

    assert!(heading.height > porthmos_ui::text::BODY_LINE, "{heading:?}");
    assert!(heading.x + heading.width <= 640.0, "{heading:?}");
    assert!(cancel.width > 30.0 && cancel.height < 2.0 * porthmos_ui::text::BODY, "{cancel:?}");
}
