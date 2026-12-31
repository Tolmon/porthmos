use iced::advanced::renderer::Headless;
use iced::advanced::widget::Operation;
use iced_runtime::user_interface::{Cache, UserInterface};
use porthmos_core::{Command, Envelope};
use porthmos_feature_node::{Answered, Host, Node, NodeCommand, Part, Virtualization};
use porthmos_ui::state::Kind;

use super::view::{Availability, Fix, Verdict, availability, banner_of, body, verdict};
use super::*;
use crate::features::Effect;

fn shell() -> Shell<'static, ()> {
    Shell::new(vec!["web".into(), "db".into()], Some("web".into()), &[])
}

fn update(page: &mut NodePage, message: Message) -> Vec<Effect<()>> {
    let mut shell = shell();
    let _: Task<Message> = page.update(&mut shell, message);
    shell.into_effects(|()| ())
}

fn old() -> Node {
    Node::Ready { version: "porthmos-node 0.1.0".into(), missing: vec![Part::Logs, Part::Metrics], host: Host::NotYet }
}

fn answered(node: Node) -> NodePage {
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
    assert_eq!((kind, fix), (Kind::OldNode, Some(Fix::Update)));
    assert!(title.contains("web") && title.contains("0.1.0") && title.contains("Log search"), "{title}");
    assert_eq!(availability(&old(), Part::Logs), Availability::NeedsUpdate);
    assert_eq!(availability(&old(), Part::Checks), Availability::Available);

    let (kind, _, _, fix) = banner_of(&Node::Absent, "web").expect("a banner");
    assert_eq!((kind, fix), (Kind::NoNode, Some(Fix::Install)));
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
async fn drawn(page: &NodePage, width: f32) -> Vec<(String, iced::Rectangle)> {
    let mut renderer =
        <iced::Renderer as Headless>::new(porthmos_ui::SANS, iced::Pixels(13.0), Some("tiny-skia")).await.unwrap();
    let palette = crate::theme::palette_for(&Default::default());
    let window = iced::Size::new(width, 600.0);
    let mut ui = UserInterface::build(body(page, &palette), window, Cache::new(), &mut renderer);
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
    let mut shell = shell();
    let _ = plans.open_built_in(&mut shell, "db".into(), BLUEPRINT);
    let chosen = plans.chosen.as_ref().expect("a plan on screen");
    assert_eq!((chosen.server(), chosen.parts[0].blueprint.name()), ("db", "node"));
    assert!(chosen.state.is_none(), "not approved, so not even checked");
}
