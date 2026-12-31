//! Focus moves without scrolling, so a field below the fold of a dialog has to be brought into view.

use iced::advanced::widget::operation::scrollable::{AbsoluteOffset, scroll_to};
use iced::advanced::widget::operation::{Focusable, Operation, Outcome, Scrollable};
use iced::advanced::widget::{Id, operate};
use iced::{Rectangle, Task, Vector};

/// Scrolls `scroller` by as little as shows the focused field inside it.
pub(crate) fn focused_field<T: Send + 'static>(scroller: Id) -> Task<T> {
    operate(Reveal { scroller, view: None, focused: None })
}

pub(crate) struct Reveal {
    pub(crate) scroller: Id,
    /// The scroller's frame, its content and how far it is scrolled.
    pub(crate) view: Option<(Rectangle, Rectangle, Vector)>,
    pub(crate) focused: Option<Rectangle>,
}

/// The new scroll position, or `None` when the field is already in view. All in the content's own coordinates.
fn offset_showing(field: f32, field_height: f32, scrolled: f32, frame_height: f32) -> Option<f32> {
    if field < scrolled {
        Some(field)
    } else if field + field_height > scrolled + frame_height {
        Some(field + field_height - frame_height)
    } else {
        None
    }
}

impl<T: Send + 'static> Operation<T> for Reveal {
    fn traverse(&mut self, traverse: &mut dyn FnMut(&mut dyn Operation<T>)) {
        traverse(self);
    }

    fn scrollable(
        &mut self, id: Option<&Id>, bounds: Rectangle, content_bounds: Rectangle, translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        if id == Some(&self.scroller) {
            self.view = Some((bounds, content_bounds, translation));
        }
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        // The page under the dialog is walked too; only a field inside the scroller's content counts.
        if state.is_focused() && self.view.is_some_and(|(_, content, _)| content.contains(bounds.center())) {
            self.focused = Some(bounds);
        }
    }

    fn finish(&self) -> Outcome<T> {
        let (Some((frame, content, translation)), Some(field)) = (self.view, self.focused) else {
            return Outcome::None;
        };
        match offset_showing(field.y - content.y, field.height, translation.y, frame.height) {
            Some(y) => {
                let offset = AbsoluteOffset { x: None, y: Some(y) };
                Outcome::Chain(Box::new(scroll_to(self.scroller.clone(), offset)))
            }
            None => Outcome::None,
        }
    }
}

#[cfg(test)]
mod tests;
