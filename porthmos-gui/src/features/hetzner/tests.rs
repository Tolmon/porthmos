use iced::advanced::renderer::Headless;
use iced::advanced::widget::Operation;
use iced_runtime::user_interface::{Cache, UserInterface};
use porthmos_feature_hetzner::{Address, Image, Location, Price, ServerList, ServerType};

use super::view::{amount, body, deletion};
use super::*;
use crate::features::Effect;

fn shell() -> Shell<'static, Modal> {
    Shell::new(Vec::new(), None, &[])
}

fn effects(shell: Shell<'static, Modal>) -> Vec<Effect<Modal>> {
    shell.into_effects(|modal| modal)
}

fn update(page: &mut Hetzner, message: Message) -> Vec<Effect<Modal>> {
    let mut shell = shell();
    let _ = page.update(&mut shell, message);
    effects(shell)
}

fn answer(page: &mut Hetzner, run: u64, reply: Reply) -> Vec<Effect<Modal>> {
    let mut shell = shell();
    let _ = page.event(&mut shell, &Envelope::new(HETZNER_ID, Answer { run, reply }));
    effects(shell)
}

fn accept(page: &mut Hetzner, modal: Modal) -> Vec<Effect<Modal>> {
    let mut shell = shell();
    let _ = page.modal_accepted(&mut shell, modal);
    effects(shell)
}

fn commands(effects: &[Effect<Modal>]) -> Vec<&HetznerCommand> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Command(Command::Feature(envelope)) => envelope.payload::<HetznerCommand>(),
            _ => None,
        })
        .collect()
}

fn setup() -> Setup {
    Setup {
        token: Some(true),
        keys: vec![PublicKey { path: "/home/u/.ssh/id_ed25519.pub".into() }],
        catalog: Some(Ok(Catalog {
            locations: vec![Location { name: "fsn1".into(), city: "Falkenstein".into(), country: "DE".into() }],
            server_types: vec![ServerType {
                name: "cx23".into(),
                cores: 2,
                memory_gb: "4".into(),
                disk_gb: 40,
                architecture: "x86".into(),
                locations: vec!["fsn1".into()],
            }],
            images: vec![Image {
                name: "ubuntu-24.04".into(),
                description: "Ubuntu 24.04".into(),
                architecture: "x86".into(),
            }],
        })),
        servers: Some(Ok(ServerList { servers: Vec::new(), more: false })),
        pending: None,
        pending_delete: None,
    }
}

fn filled() -> Hetzner {
    let mut page = Hetzner::default();
    update(&mut page, Message::Refresh);
    answer(&mut page, 1, Reply::Setup(setup()));
    for message in [
        Message::Name("web-1".into()),
        Message::Location("fsn1".into()),
        Message::Type("cx23".into()),
        Message::Image("ubuntu-24.04".into()),
    ] {
        update(&mut page, message);
    }
    page
}

fn quote(run: u64, order: Order) -> Quote {
    let price = Price { hourly: "0.0070000000".into(), monthly: "4.5100000000".into() };
    Quote { run, order, currency: "EUR".into(), server: price.clone(), ipv4: price }
}

fn server() -> Server {
    Server {
        id: 7,
        name: "web-1".into(),
        status: "initializing".into(),
        ipv4: "203.0.113.9".into(),
        server_type: "cx23".into(),
        location: "fsn1".into(),
        identity: Some("/home/u/.ssh/id_ed25519".into()),
    }
}

/// A page whose order was reviewed and accepted once; its create is run 3.
fn confirmed() -> Hetzner {
    let mut page = filled();
    let asked = update(&mut page, Message::Review);
    let [HetznerCommand::Quote { run: 2, order }] = commands(&asked)[..] else { panic!("no quote asked") };
    let quote = quote(2, order.clone());
    let shown = answer(&mut page, 2, Reply::Quoted(Ok(quote.clone())));
    assert_eq!(shown, [Effect::Modal(Modal::Review(Box::new(quote.clone())))]);
    let sent = accept(&mut page, Modal::Review(Box::new(quote.clone())));
    assert!(matches!(commands(&sent)[..], [HetznerCommand::Create { run: 3, quote: 2 }]));
    assert!(accept(&mut page, Modal::Review(Box::new(quote))).is_empty(), "a second accept creates nothing");
    page
}

#[test]
fn only_accepting_the_review_sends_a_create_and_only_once() {
    let mut page = confirmed();
    assert!(page.busy());
    assert!(update(&mut page, Message::Review).is_empty());
    assert!(update(&mut page, Message::Done).is_empty() && page.busy());
}

#[test]
fn a_new_server_is_saved_as_a_connection_with_its_key() {
    let mut page = confirmed();
    let saved = answer(&mut page, 3, Reply::Created(Ok(server())));
    let [Effect::Command(Command::SaveProfile { original: None, draft })] = &saved[..] else { panic!("{saved:?}") };
    assert_eq!((draft.name.as_str(), draft.host.as_str(), draft.username.as_str()), ("web-1", "203.0.113.9", "root"));
    assert_eq!(draft.options["identity_file"], "/home/u/.ssh/id_ed25519");
    assert!(update(&mut page, Message::InstallNode).is_empty(), "not connected yet");
    let mut open = Shell::new(vec!["web-1".into()], None, &[]);
    let _ = page.update(&mut open, Message::InstallNode);
    assert_eq!(effects(open), [Effect::Plan { connection: "web-1".into(), blueprint: "node" }]);
}

#[test]
fn a_taken_connection_name_gets_a_number() {
    let entry = |name: &str| {
        porthmos_core::profiles::ConnectionEntry::orphan_labels(
            name.into(),
            Default::default(),
            porthmos_core::profiles::ConnectionSource::MissingSshHost,
        )
    };
    assert_eq!(free_name("web-1", &[entry("web-1"), entry("web-1-2")]), "web-1-3");
}

#[test]
fn a_lost_reply_offers_a_check_and_no_new_order() {
    let mut page = confirmed();
    let pending = Pending { name: "web-1".into(), marker: "ab".into(), identity: None, summary: String::new() };
    answer(&mut page, 3, Reply::Created(Err(Failure::Unknown(pending))));
    assert!(update(&mut page, Message::Review).is_empty());
    let sent = update(&mut page, Message::Check);
    assert!(matches!(commands(&sent)[..], [HetznerCommand::Check { run: 4, .. }]));
    assert!(update(&mut page, Message::Check).is_empty(), "one check at a time");
}

#[test]
fn the_token_is_sent_once_and_never_printed() {
    let mut page = Hetzner::default();
    let typed = Message::Token(Typed::new("tok-SECRET".into()));
    assert!(!format!("{typed:?}").contains("SECRET"));
    update(&mut page, typed);
    let sent = update(&mut page, Message::SaveToken);
    assert!(matches!(commands(&sent)[..], [HetznerCommand::SetToken { .. }]));
    assert_eq!(page.token.text(), "");
}

#[test]
fn prices_keep_two_decimals_at_least() {
    assert_eq!(amount("4.5100000000"), "4.51");
    assert_eq!(amount("0.0070000000"), "0.007");
    assert_eq!(amount("5.0000"), "5.00");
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

/// Draws off screen and checks that each text is there and does not stick out sideways.
async fn shows(element: iced::Element<'_, Message>, width: f32, wanted: &[&str]) {
    let mut renderer =
        <iced::Renderer as Headless>::new(porthmos_ui::SANS, iced::Pixels(13.0), Some("tiny-skia")).await.unwrap();
    let window = iced::Size::new(width, 1400.0);
    let mut ui = UserInterface::build(element, window, Cache::new(), &mut renderer);
    let mut texts = Texts::default();
    ui.operate(&renderer, &mut texts);
    for wanted in wanted {
        let found = texts.0.iter().find(|(text, _)| text.starts_with(wanted));
        let (_, at) = found.unwrap_or_else(|| panic!("{wanted} at {width}: {:?}", texts.0));
        assert!(at.width > 0.0 && at.x + at.width <= width, "{wanted} {at:?}");
    }
}

#[tokio::test]
async fn every_state_is_drawn_in_a_wide_and_a_small_window() {
    let form = filled();
    let mut empty = Hetzner::default();
    update(&mut empty, Message::Refresh);
    answer(
        &mut empty,
        1,
        Reply::Setup(Setup {
            token: None,
            keys: Vec::new(),
            catalog: None,
            servers: None,
            pending: None,
            pending_delete: None,
        }),
    );
    let mut made = confirmed();
    answer(&mut made, 3, Reply::Created(Ok(server())));
    let mut lost = confirmed();
    let pending = Pending { name: "web-1".into(), marker: "ab".into(), identity: None, summary: String::new() };
    answer(&mut lost, 3, Reply::Created(Err(Failure::Unknown(pending))));
    let order = form.order().unwrap();
    let palette = crate::theme::palette_for(&Default::default());
    for width in [900.0, 320.0] {
        shows(body(&empty, &palette), width, &["Save token"]).await;
        shows(body(&form, &palette), width, &["Server type", "Review…", "Forget token…"]).await;
        shows(body(&made, &palette), width, &["web-1 was created.", "Show connections"]).await;
        shows(body(&lost, &palette), width, &["The reply was lost", "Check again"]).await;
        let shown = quote(2, order.clone());
        shows(
            view::review(&form, &shown, &palette),
            width,
            &["Type: cx23", "Location: fsn1", "Image: ubuntu-24.04", "Server: 4.51 EUR", "Public IPv4"],
        )
        .await;
    }
}

#[test]
fn an_unknown_create_from_an_earlier_run_is_shown_and_dismissed() {
    let pending = Pending { name: "web-1".into(), marker: "ab".into(), identity: None, summary: String::new() };
    let mut page = Hetzner::default();
    update(&mut page, Message::Refresh);
    answer(&mut page, 1, Reply::Setup(Setup { pending: Some(pending), ..setup() }));
    assert!(matches!(page.result, Some(Outcome::Unknown { checking: false, .. })));

    let sent = update(&mut page, Message::Done);
    assert!(matches!(commands(&sent)[..], [HetznerCommand::Dismiss { .. }]));
    assert!(page.result.is_none());
}

/// A page that lists one server for each name and address; ids count from 1.
fn listing(servers: &[(&str, &str)]) -> Hetzner {
    let servers = (1..)
        .zip(servers)
        .map(|(id, (name, ipv4))| Server { id, name: (*name).into(), ipv4: (*ipv4).into(), identity: None, ..server() })
        .collect();
    let mut page = Hetzner::default();
    update(&mut page, Message::Refresh);
    let list = Some(Ok(ServerList { servers, more: true }));
    answer(&mut page, 1, Reply::Setup(Setup { servers: list, ..setup() }));
    page
}

fn entry(name: &str, host: &str) -> ConnectionEntry {
    let mut entry = ConnectionEntry::orphan_labels(
        name.into(),
        Default::default(),
        porthmos_core::profiles::ConnectionSource::MissingSshHost,
    );
    entry.host = host.into();
    entry
}

#[test]
fn a_listed_server_is_saved_once_under_a_plain_name() {
    let mut page = listing(&[("web 1\u{202e}", "203.0.113.9"), ("no-address", ""), ("odd", "evil.example")]);
    let sent = update(&mut page, Message::Save(1));
    let [Effect::Command(Command::SaveProfile { original: None, draft })] = &sent[..] else { panic!("{sent:?}") };
    assert_eq!((draft.name.as_str(), draft.host.as_str()), ("hetzner-1", "203.0.113.9"));
    assert!(draft.options.is_empty(), "no key is guessed");
    assert!(update(&mut page, Message::Save(1)).is_empty(), "already on its way");
    for id in [2, 3, 99] {
        assert!(update(&mut page, Message::Save(id)).is_empty(), "{id}");
    }

    let entries = [entry("mine", "203.0.113.9")];
    let mut shell = Shell::new(Vec::new(), None, &entries);
    let _ = page.update(&mut shell, Message::Save(1));
    assert!(shell.into_effects(|modal: Modal| modal).is_empty(), "saved already");
}

#[tokio::test]
async fn the_server_list_is_drawn_in_a_wide_and_a_small_window() {
    let mut page = listing(&[("web-1", "203.0.113.9"), ("db-1", "203.0.113.10")]);
    page.entries_changed(&[entry("database", "203.0.113.10")]);
    let palette = crate::theme::palette_for(&Default::default());
    for width in [900.0, 320.0] {
        let wanted = [
            "Servers in this project",
            "web-1",
            "cx23 · fsn1 · 203.0.113.9",
            "Save as connection",
            "Saved as the connection database.",
            "Only the first 2",
        ];
        shows(body(&page, &palette), width, &wanted).await;
    }
    let none = listing(&[]);
    shows(body(&none, &palette), 320.0, &["This project has no servers."]).await;
}

fn plan(run: u64) -> Deletion {
    Deletion {
        run,
        id: 1,
        name: "web-1".into(),
        ipv4: Some(Address { ip: "203.0.113.9".into(), kept: false }),
        ipv6: Some(Address { ip: "2001:db8::/64".into(), kept: true }),
        backups_on: true,
        backups: 7,
        volumes: 2,
        floating_ips: 1,
    }
}

/// A listing whose delete dialog for server 1 is open; the plan is run 2.
fn asked() -> Hetzner {
    let mut page = listing(&[("web-1", "203.0.113.9")]);
    let sent = update(&mut page, Message::Delete(1));
    assert!(matches!(commands(&sent)[..], [HetznerCommand::PlanDelete { run: 2, id: 1 }]));
    let shown = answer(&mut page, 2, Reply::Planned(Ok(plan(2))));
    assert_eq!(shown, [Effect::Modal(Modal::Delete(Box::new(plan(2))))]);
    page
}

#[test]
fn only_the_exact_name_deletes_and_only_once() {
    let mut page = asked();
    let mut modal = Modal::Delete(Box::new(plan(2)));
    assert_eq!(page.modal_enter(&modal), Enter::Ignored);
    for typed in ["", "web", "WEB-1", "web-1 "] {
        update(&mut page, Message::Confirm(typed.into()));
        assert!(page.modal_refuses(&mut modal), "{typed}");
        assert!(accept(&mut page, modal.clone()).is_empty(), "{typed}");
    }
    update(&mut page, Message::Confirm("web-1".into()));
    assert!(!page.modal_refuses(&mut modal));
    let sent = accept(&mut page, modal.clone());
    assert!(matches!(commands(&sent)[..], [HetznerCommand::Delete { run: 3, plan: 2, .. }]));
    assert!(accept(&mut page, modal).is_empty());
    assert!(update(&mut page, Message::Delete(1)).is_empty(), "one delete at a time");

    let gone = PendingDelete { id: 1, name: "web-1".into(), token_changed: false };
    let reloaded = answer(&mut page, 3, Reply::Deleted(Ok(gone)));
    assert!(matches!(commands(&reloaded)[..], [HetznerCommand::Open { .. }]));
    assert!(matches!(page.removal, Some(Removal::Deleted { .. })));
}

#[test]
fn an_unknown_delete_offers_a_check_and_blocks_another() {
    let pending = PendingDelete { id: 1, name: "web-1".into(), token_changed: false };
    let mut page = listing(&[("web-1", "203.0.113.9")]);
    update(&mut page, Message::Refresh);
    answer(&mut page, 2, Reply::Setup(Setup { pending_delete: Some(pending), ..setup() }));
    assert!(update(&mut page, Message::Delete(1)).is_empty());
    let sent = update(&mut page, Message::CheckDelete);
    assert!(matches!(commands(&sent)[..], [HetznerCommand::CheckDelete { .. }]));
    assert!(update(&mut page, Message::CheckDelete).is_empty() && update(&mut page, Message::DeleteDone).is_empty());
}

#[tokio::test]
async fn the_delete_dialog_says_what_is_lost() {
    let mut page = asked();
    page.entries_changed(&[entry("mine", "203.0.113.9")]);
    let palette = crate::theme::palette_for(&Default::default());
    let plan = plan(2);
    let wanted = [
        "Server web-1 (id 1)",
        "Its backups are deleted with it (7 now).",
        "Snapshots you made",
        "The address 203.0.113.9 is deleted",
        "The address 2001:db8::/64 stays",
        "Attached volumes (2)",
        "Floating IPs (1)",
        "The saved connection mine",
        "Type web-1 to confirm.",
    ];
    for width in [408.0, 320.0] {
        shows(deletion(&page, &plan, &palette), width, &wanted).await;
    }
}
