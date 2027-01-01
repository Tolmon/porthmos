use iced::advanced::renderer::Headless;
use iced::advanced::widget::Operation;
use iced_runtime::user_interface::{Cache, UserInterface};
use porthmos_core::{Command, Envelope};
use porthmos_feature_node::{
    Answered, Figures, History, Host, Node, NodeCommand, Part, Point, Range, Recalled, Usage, Virtualization,
};
use porthmos_ui::state::Kind;

use super::history::{Unit, container_panels, server_panels, shown_container};
use super::view::{Availability, Fix, Verdict, availability, banner_of, body, verdict};
use super::*;
use crate::features::Effect;

pub(super) fn shell() -> Shell<'static, ()> {
    Shell::new(vec!["web".into(), "db".into()], Some("web".into()), &[])
}

pub(super) fn update(page: &mut NodePage, message: Message) -> Vec<Effect<()>> {
    let mut shell = shell();
    let _: Task<Message> = page.update(&mut shell, message);
    shell.into_effects(|()| ())
}

fn old() -> Node {
    Node::Ready { version: "porthmos-node 0.1.0".into(), missing: vec![Part::Logs, Part::Metrics], host: Host::NotYet }
}

pub(super) fn answered(node: Node) -> NodePage {
    let mut page = NodePage::default();
    update(&mut page, Message::Refresh);
    let answer = Answered { run: 1, node: Some(node) };
    let _ = page.event(&mut shell(), &Envelope::new(NODE_ID, answer));
    page
}

#[test]
fn an_answer_is_shown_only_for_the_server_and_request_it_belongs_to() {
    let mut page = NodePage::default();
    let effects = update(&mut page, Message::Refresh);
    assert!(matches!(&effects[..], [Effect::Command(Command::Feature(envelope))]
        if matches!(envelope.payload(), Some(NodeCommand::Ask { run: 1, connection }) if connection == "web")));
    update(&mut page, Message::Connection("db".into()));
    let late = Answered { run: 1, node: Some(Node::Absent) };
    let _ = page.event(&mut shell(), &Envelope::new(NODE_ID, late));
    assert!(page.current().is_none() && page.waiting());
}

#[test]
fn a_missing_feature_is_greyed_and_the_banner_offers_the_fix() {
    let (kind, title, _, fix) = banner_of(&old(), "web").expect("a banner");
    assert_eq!((kind, fix), (Kind::Warning, Some(Fix::Update)));
    assert!(title.contains("web") && title.contains("0.1.0") && title.contains("Log search"), "{title}");
    assert_eq!(availability(&old(), Part::Logs), Availability::NeedsUpdate);
    assert_eq!(availability(&old(), Part::Checks), Availability::Available);

    let (kind, _, _, fix) = banner_of(&Node::Absent, "web").expect("a banner");
    assert_eq!((kind, fix), (Kind::Info, Some(Fix::Install)));
    assert_eq!(availability(&Node::Absent, Part::Logs), Availability::NotInstalled);
}

#[test]
fn nothing_is_offered_where_a_plan_would_not_help() {
    for node in
        [Node::Denied, Node::Refused("node.busy".into()), Node::Unreachable, Node::TooNew { version: "9".into() }]
    {
        assert_eq!(banner_of(&node, "web").expect("a banner").3, None, "{node:?}");
        assert_eq!(availability(&node, Part::Logs), Availability::Unknown);
    }
    let complete = Node::Ready { version: "1".into(), missing: Vec::new(), host: Host::NotYet };
    assert!(banner_of(&complete, "web").is_none());
}

#[test]
fn the_fix_opens_the_node_plan_for_the_chosen_server() {
    let mut page = answered(old());
    let effects = update(&mut page, Message::Plan);
    assert_eq!(effects, [Effect::Plan { connection: "web".into(), blueprint: BLUEPRINT }]);
}

fn with(host: Host) -> Node {
    Node::Ready { version: "1".into(), missing: Vec::new(), host }
}

fn found(cpu: Option<bool>, kvm: bool, libvirt: bool) -> Node {
    with(Host::Reported(Virtualization { cpu, kvm, nested: Some(true), libvirt }))
}

#[test]
fn only_a_report_that_says_so_makes_a_server_capable() {
    let yes = Verdict::Capable { nested: Some(true) };
    assert_eq!(verdict(&found(Some(true), true, true)), yes);
    assert_eq!(verdict(&found(None, true, true)), yes, "a CPU that cannot be read, with KVM loaded");
    let no = |why: &[&'static str]| Verdict::NotCapable(why.to_vec());
    assert_eq!(verdict(&found(Some(false), true, true)), no(&["vm_no_cpu"]));
    assert_eq!(verdict(&found(Some(false), false, false)), no(&["vm_no_cpu", "vm_no_libvirt"]));
    assert_eq!(verdict(&found(None, false, true)), no(&["vm_no_kvm"]));
    assert_eq!(verdict(&found(Some(true), true, false)), no(&["vm_no_libvirt"]));
    let unread = [Host::NotOffered, Host::NotYet, Host::NotRead, Host::Refused("x".into()), Host::NoAnswer];
    let nodes = unread.map(with).into_iter().chain([Node::Absent, Node::Denied, Node::Silent, Node::Unreachable]);
    for node in nodes {
        assert!(matches!(verdict(&node), Verdict::Unknown { .. }), "{node:?}");
    }
}

#[tokio::test]
async fn whether_the_server_can_run_machines_is_drawn_with_its_reason() {
    let page = answered(found(Some(true), true, false));
    for width in [1100.0, 640.0] {
        let texts = drawn(&page, width).await;
        for wanted in ["Virtual machines", "Cannot run virtual machines", "libvirt is not installed on web."] {
            let (_, at) = texts.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted} {width}"));
            assert!(at.width > 0.0 && at.x + at.width <= width && at.y + at.height <= 600.0, "{wanted} {at:?}");
        }
    }
}

#[derive(Default)]
struct Texts(Vec<(String, iced::Rectangle)>);

impl Operation for Texts {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
        self.0.push((text.to_string(), bounds));
    }
}

/// What the page draws, off screen, in a window of this width.
pub(super) async fn drawn(page: &NodePage, width: f32) -> Vec<(String, iced::Rectangle)> {
    let palette = crate::theme::palette_for(&Default::default());
    drawn_element(body(page, &palette), width).await
}

pub(super) async fn drawn_element(element: iced::Element<'_, Message>, width: f32) -> Vec<(String, iced::Rectangle)> {
    let mut renderer =
        <iced::Renderer as Headless>::new(porthmos_ui::SANS, iced::Pixels(13.0), Some("tiny-skia")).await.unwrap();
    let window = iced::Size::new(width, 600.0);
    let mut ui = UserInterface::build(element, window, Cache::new(), &mut renderer);
    let mut texts = Texts::default();
    ui.operate(&renderer, &mut texts);
    texts.0
}

#[tokio::test]
async fn an_old_node_is_drawn_with_its_banner_and_greyed_features_on_screen() {
    let mut page = answered(old());
    for width in [1100.0, 640.0] {
        let texts = drawn(&page, width).await;
        for wanted in ["Update Node", "Needs an update", "Available", "Log search"] {
            let (_, at) = texts.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted} {width}"));
            assert!(at.width > 0.0 && at.x + at.width <= width && at.y + at.height <= 600.0, "{wanted} {at:?}");
        }
    }
    update(&mut page, Message::Fold);
    assert!(!drawn(&page, 1100.0).await.iter().any(|(text, _)| text == "Update Node"), "folded to one line");
}

#[test]
fn the_built_in_node_blueprint_is_shown_for_that_server_and_nothing_runs() {
    let mut plans = crate::features::plans::Plans::default();
    let mut shell = Shell::new(vec!["db".into()], Some("db".into()), &[]);
    let _ = plans.open_built_in(&mut shell, "db".into(), BLUEPRINT);
    let chosen = plans.chosen.as_ref().expect("a plan on screen");
    assert_eq!((chosen.server(), chosen.parts[0].blueprint.name()), ("db", "node"));
    assert!(chosen.state.is_none(), "not approved, so not even checked");
}

fn figures() -> Figures {
    let day = Range::Day.length();
    let to = 1_800_000_000_000;
    let step = Range::Day.step();
    let points: Vec<Point> = (0..day / step)
        // A gap of two hours, as after the Node was stopped.
        .filter(|n| !(60..72).contains(n))
        .map(|n| Point {
            at: to - day + n * step,
            cpu_percent: Some(20.0 + 40.0 * ((n as f32 / 11.0).sin().abs())),
            memory_used: Some((3 << 30) + n * (8 << 20)),
            memory_total: Some(8 << 30),
            received: Some(200_000 + (n % 17) * 30_000),
            sent: Some(40_000 + (n % 5) * 9_000),
        })
        .collect();
    let used = points
        .iter()
        .map(|p| Usage {
            at: p.at,
            cpu_millicores: Some((p.at / step % 23) as u32 * 70),
            memory_bytes: p.memory_used,
            received: p.received.map(|rate| rate / 2),
            sent: p.sent,
        })
        .collect();
    let containers = [("web-1".to_string(), used), ("db\u{202e}-1".to_string(), Vec::new())].into();
    Figures { from: to - day, to, points, containers, partial: false }
}

pub(super) fn complete() -> Node {
    with(Host::NotYet)
}

pub(super) fn command(effects: &[Effect<()>]) -> &NodeCommand {
    match effects {
        [Effect::Command(Command::Feature(envelope))] => envelope.payload().expect("a command"),
        other => panic!("{other:?}"),
    }
}

fn recalled(page: &mut NodePage, run: u64, history: History) {
    let answer = Recalled { run, history: Some(history) };
    let _ = page.event(&mut shell(), &Envelope::new(NODE_ID, answer));
}

#[test]
fn history_is_asked_only_when_shown_and_a_late_answer_is_dropped() {
    let mut page = answered(complete());
    let effects = update(&mut page, Message::Tab(Tab::History));
    let &NodeCommand::History { run, range, .. } = command(&effects) else { panic!("history") };
    assert_eq!(range, Range::Day);
    assert!(update(&mut page, Message::Tab(Tab::History)).is_empty(), "already asked");

    let effects = update(&mut page, Message::Range(Range::Year));
    assert!(matches!(command(&effects), NodeCommand::History { range: Range::Year, .. }));
    recalled(&mut page, run, History::Read(figures()));
    assert!(page.history().is_none(), "the answer for the other range");
    recalled(&mut page, run + 2, History::NoAnswer);
    assert_eq!(page.history(), Some(Some(&History::NoAnswer)));

    update(&mut page, Message::Connection("db".into()));
    assert!(page.history().is_none(), "the history of another server");
}

#[test]
fn a_node_that_records_nothing_is_not_asked_for_history() {
    let mut page = answered(old());
    assert!(update(&mut page, Message::Tab(Tab::History)).is_empty());
}

#[test]
fn a_chart_reads_its_figures_in_round_units() {
    let [cpu, memory, network] = server_panels(&figures());
    assert_eq!((cpu.top, memory.top), (Some(100.0), Some((8u64 << 30) as f64)));
    assert_eq!(network.traces.len(), 2);
    let [_, _, traffic] = container_panels(&figures(), "web-1");
    assert_eq!((traffic.unit, traffic.traces[0].points[0].1), (Unit::Rate, 100_000.0));
    let [_, _, unrecorded] = container_panels(&figures(), "db\u{202e}-1");
    assert!(unrecorded.traces.iter().all(|trace| trace.points.is_empty()));
    assert_eq!(Unit::Percent.top(0.0), 10.0);
    assert_eq!(Unit::Percent.top(161.0), 200.0);
    assert_eq!(Unit::Rate.top(0.0), 1024.0);
    assert_eq!(Unit::Rate.top(3000.0), 4096.0);
    assert!(Unit::Bytes.top(f64::from(u32::MAX) * 1e12).is_finite());
    let figures = figures();
    assert_eq!(shown_container(&figures, Some("web-1")), Some("web-1"));
    assert_eq!(shown_container(&figures, Some("gone")), Some("db\u{202e}-1"));
    assert!(server_panels(&Figures::default())[0].summary(&server_panels(&Figures::default())[0].traces[0]).is_none());
}

#[tokio::test]
async fn the_history_is_drawn_with_its_ranges_and_latest_values() {
    let mut page = answered(complete());
    let effects = update(&mut page, Message::Tab(Tab::History));
    let &NodeCommand::History { run, .. } = command(&effects) else { panic!("history") };
    recalled(&mut page, run, History::Read(figures()));
    update(&mut page, Message::Container("web-1".into()));
    for width in [1100.0, 480.0] {
        let texts = drawn(&page, width).await;
        for wanted in ["1 hour", "24 hours", "7 days", "1 year", "CPU", "Memory", "Network"] {
            let (_, at) = texts.iter().find(|(text, _)| text == wanted).unwrap_or_else(|| panic!("{wanted} {width}"));
            assert!(at.width > 0.0 && at.x + at.width <= width, "{wanted} {at:?}");
        }
    }
}
