use iced::alignment::Vertical;
use iced::widget::canvas::{self, Canvas, Path, Stroke};
use iced::widget::text::Alignment;
use iced::{Color, Element, Event, Length, Pixels, Point, Rectangle, Renderer, Size, Theme, mouse};

use crate::font::SANS;
use crate::palette::Palette;
use crate::text as scale;

/// Height of a chart, with the line of the read-out above the plot and of the times below it.
pub const HEIGHT: f32 = 128.0;
/// Width kept left of the plot for the value labels.
const GUTTER: f32 = 72.0;
const BAND: f32 = scale::SMALL_LINE;
const LINE: f32 = 2.0;
const GRID: f32 = 1.0;
const MARK: f32 = 4.0;
const RING: f32 = 2.0;

/// One line of a chart.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// What the line is drawn in.
    pub color: Color,
    /// `(x, y)`, with `x` rising.
    pub points: Vec<(f64, f64)>,
}

/// What a line chart shows. The app names the lines itself, in a legend of its own.
pub struct Chart {
    /// The lines, drawn in this order.
    pub lines: Vec<Line>,
    /// The `x` of the left and right edge.
    pub span: (f64, f64),
    /// The `y` of the top edge; the bottom is zero.
    pub top: f64,
    /// Points further apart than this in `x` are not joined, so that a gap in the data stays a gap.
    pub gap: f64,
    /// The values at the top, the middle and the bottom.
    pub y_labels: [String; 3],
    /// The left and right end of the `x` axis.
    pub x_labels: [String; 2],
    /// What to say about the point under the pointer, given its `x`.
    pub readout: Box<dyn Fn(f64) -> String>,
}

/// A line chart of values over time, as wide as its space and [`HEIGHT`] high. Under the pointer it shows a
/// crosshair and the read-out.
pub fn chart<'a, M: 'a>(chart: Chart, palette: &Palette) -> Element<'a, M> {
    Canvas::new(Plot { chart, palette: *palette }).width(Length::Fill).height(Length::Fixed(HEIGHT)).into()
}

/// The runs of points that are joined: cut where `x` jumps by more than `gap`.
fn runs(points: &[(f64, f64)], gap: f64) -> impl Iterator<Item = &[(f64, f64)]> {
    points.chunk_by(move |a, b| b.0 - a.0 <= gap)
}

/// The `x` of the point nearest to `x`, of any line.
fn nearest(lines: &[Line], x: f64) -> Option<f64> {
    lines
        .iter()
        .flat_map(|line| &line.points)
        .map(|point| point.0)
        .min_by(|a, b| (a - x).abs().total_cmp(&(b - x).abs()))
}

/// Where a value is drawn. What is outside the axes is held at their edge.
fn place(area: Rectangle, span: (f64, f64), top: f64, (x, y): (f64, f64)) -> Point {
    let share = |part: f64, whole: f64| if whole > 0.0 { (part / whole).clamp(0.0, 1.0) as f32 } else { 0.0 };
    Point::new(area.x + area.width * share(x - span.0, span.1 - span.0), area.y + area.height * (1.0 - share(y, top)))
}

fn plot_area(size: Size) -> Rectangle {
    Rectangle {
        x: GUTTER,
        y: BAND + MARK,
        width: (size.width - GUTTER - MARK).max(0.0),
        height: (size.height - 2.0 * (BAND + MARK)).max(0.0),
    }
}

struct Plot {
    chart: Chart,
    palette: Palette,
}

impl Plot {
    fn words(&self, frame: &mut canvas::Frame, content: &str, at: Point, align_x: Alignment, align_y: Vertical) {
        frame.fill_text(canvas::Text {
            content: content.to_string(),
            position: at,
            color: self.palette.fg_dim,
            size: Pixels(scale::SMALL),
            font: SANS,
            align_x,
            align_y,
            ..canvas::Text::default()
        });
    }
}

impl<M> canvas::Program<M> for Plot {
    type State = ();

    fn update(&self, _: &mut (), event: &Event, _: Rectangle, _: mouse::Cursor) -> Option<canvas::Action<M>> {
        matches!(event, Event::Mouse(mouse::Event::CursorMoved { .. } | mouse::Event::CursorLeft))
            .then(canvas::Action::request_redraw)
    }

    fn draw(
        &self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, cursor: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut frame = canvas::Frame::new(renderer, bounds.size());
        let area = plot_area(bounds.size());
        let chart = &self.chart;
        let at = |point| place(area, chart.span, chart.top, point);

        for (step, label) in chart.y_labels.iter().enumerate() {
            let y = area.y + area.height * step as f32 / 2.0;
            frame.fill_rectangle(Point::new(area.x, y), Size::new(area.width, GRID), self.palette.line);
            let left = Point::new(area.x - crate::spacing::SM, y);
            self.words(&mut frame, label, left, Alignment::Right, Vertical::Center);
        }
        let [start, end] = &chart.x_labels;
        let below = area.y + area.height + MARK;
        self.words(&mut frame, start, Point::new(area.x, below), Alignment::Left, Vertical::Top);
        self.words(&mut frame, end, Point::new(area.x + area.width, below), Alignment::Right, Vertical::Top);

        for line in &chart.lines {
            for run in runs(&line.points, chart.gap) {
                let Some((&first, rest)) = run.split_first() else { continue };
                if rest.is_empty() {
                    // A lone point would not show as a line.
                    frame.fill(&Path::circle(at(first), LINE), line.color);
                    continue;
                }
                let path = Path::new(|builder| {
                    builder.move_to(at(first));
                    rest.iter().for_each(|&point| builder.line_to(at(point)));
                });
                frame.stroke(&path, Stroke::default().with_color(line.color).with_width(LINE));
            }
        }

        let pointed = cursor.position_in(bounds).filter(|to| to.x >= area.x && to.x <= area.x + area.width);
        if let Some(to) = pointed
            && area.width > 0.0
        {
            let x = chart.span.0 + f64::from((to.x - area.x) / area.width) * (chart.span.1 - chart.span.0);
            if let Some(x) = nearest(&chart.lines, x) {
                let across = at((x, 0.0)).x;
                frame.fill_rectangle(
                    Point::new(across, area.y),
                    Size::new(GRID, area.height),
                    self.palette.line_strong,
                );
                for line in &chart.lines {
                    if let Some(&point) = line.points.iter().find(|point| point.0 == x) {
                        frame.fill(&Path::circle(at(point), MARK + RING), self.palette.bg);
                        frame.fill(&Path::circle(at(point), MARK), line.color);
                    }
                }
                let top = Point::new(area.x + area.width, 0.0);
                self.words(&mut frame, &(chart.readout)(x), top, Alignment::Right, Vertical::Top);
            }
        }
        vec![frame.into_geometry()]
    }
}

#[cfg(test)]
mod tests;
