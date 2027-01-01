use std::sync::Mutex as StdMutex;

use porthmos_connections::secrets::{DATA_KEY_ACCOUNT, Secrets, TestBackend};
use porthmos_storage::seal::DataKey;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

use super::*;

const TOKEN: &str = "tok-SECRET-0123456789";
const KEY_LINE: &str = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexample me@host";

/// How the fake answers the one create request.
#[derive(Clone, Copy, PartialEq)]
enum OnCreate {
    Created,
    /// Makes the server and drops the connection.
    Lost,
    /// Drops the connection and makes nothing.
    Dropped,
    Refused,
}

#[derive(Default)]
struct Cloud {
    /// Method, path with query, and body of every request.
    seen: Vec<(String, String, String)>,
    keys: Vec<Value>,
    server: Option<Value>,
    /// The server list never ends.
    endless: bool,
    on_delete: OnDelete,
    deleted: bool,
    protected: bool,
    volumes: Vec<u64>,
}

/// How the fake answers the one delete request.
#[derive(Default, Clone, Copy, PartialEq)]
enum OnDelete {
    #[default]
    Deleted,
    /// Deletes the server and drops the connection.
    Lost,
    /// Drops the connection and deletes nothing.
    Dropped,
    Refused,
    ActionFailed,
}

fn server_json() -> Value {
    json!({"id": 7, "name": "web-1", "status": "running", "public_net": {"ipv4": {"ip": "203.0.113.9"}},
        "server_type": {"name": "cx23"}, "location": {"name": "fsn1"}})
}

fn amounts(location: &str, monthly: &str) -> Value {
    json!({"location": location, "price_hourly": {"net": "0", "gross": "0.0070"},
        "price_monthly": {"net": "0", "gross": monthly}})
}

fn answer(cloud: &mut Cloud, on_create: OnCreate, method: &str, path: &str, body: &str) -> Option<(u16, Value)> {
    let route = path.split('?').next().unwrap_or_default();
    Some(match (method, route) {
        ("GET", "/locations") => {
            (200, json!({"locations": [{"name": "fsn1", "city": "Falkenstein", "country": "DE"}]}))
        }
        // Two pages, so the second one has to be asked for.
        ("GET", "/server_types") if path.contains("page=1&") => {
            (200, json!({"server_types": [], "meta": {"pagination": {"next_page": 2}}}))
        }
        ("GET", "/server_types") => (
            200,
            json!({"server_types": [{"name": "cx23", "cores": 2, "memory": 4, "disk": 40, "architecture": "x86",
                "prices": [amounts("fsn1", "4.5100")],
                "locations": [{"name": "fsn1", "available": true, "deprecation": null},
                    {"name": "nbg1", "available": false, "deprecation": null}]}]}),
        ),
        ("GET", "/images") if path.contains("type=backup&bound_to=7") => (200, json!({"images": [{}, {}]})),
        ("GET", "/images") => (
            200,
            json!({"images": [{"name": "ubuntu-24.04", "description": "Ubuntu 24.04", "architecture": "x86",
                "deprecation": null}]}),
        ),
        ("GET", "/pricing") => (
            200,
            json!({"pricing": {"currency": "EUR",
                "primary_ips": [{"type": "ipv4", "prices": [amounts("fsn1", "0.6000")]}]}}),
        ),
        ("GET", "/ssh_keys") => (200, json!({"ssh_keys": cloud.keys})),
        ("POST", "/ssh_keys") => {
            let sent: Value = serde_json::from_str(body).unwrap();
            cloud.keys.push(json!({"id": 3, "public_key": sent["public_key"]}));
            (201, json!({"ssh_key": {"id": 3}}))
        }
        ("POST", "/servers") => match on_create {
            OnCreate::Refused => {
                (409, json!({"error": {"code": "uniqueness_error", "message": format!("name is used {TOKEN}")}}))
            }
            OnCreate::Dropped => return None,
            OnCreate::Lost => {
                cloud.server = Some(server_json());
                return None;
            }
            OnCreate::Created => {
                cloud.server = Some(server_json());
                (
                    201,
                    json!({"server": server_json(), "action": {"id": 11, "status": "running", "error": null},
                    "next_actions": [], "root_password": null}),
                )
            }
        },
        ("GET", "/servers") if cloud.endless => {
            let page: u64 = path.split("page=").nth(1).unwrap().split('&').next().unwrap().parse().unwrap();
            let mut listed = server_json();
            listed["name"] = json!(format!("{TOKEN}-{page}"));
            listed["public_net"] = json!({"ipv4": null});
            (200, json!({"servers": [listed], "meta": {"pagination": {"next_page": page + 1}}}))
        }
        ("GET", "/servers") => (200, json!({"servers": cloud.server.iter().collect::<Vec<_>>()})),
        ("GET", "/servers/7") if cloud.deleted => {
            (404, json!({"error": {"code": "not_found", "message": "server not found"}}))
        }
        ("GET", "/servers/7") => {
            let mut server = server_json();
            server["protection"] = json!({"delete": cloud.protected, "rebuild": false});
            server["backup_window"] = json!("22-02");
            server["volumes"] = json!(cloud.volumes);
            server["public_net"] = json!({"ipv4": {"id": 41, "ip": "203.0.113.9"}, "ipv6": {"id": 42, "ip": "2001:db8::/64"},
                    "floating_ips": [5]});
            (200, json!({"server": server}))
        }
        ("GET", "/primary_ips/41") => (200, json!({"primary_ip": {"ip": "203.0.113.9", "auto_delete": true}})),
        ("GET", "/primary_ips/42") => (200, json!({"primary_ip": {"ip": "2001:db8::/64", "auto_delete": false}})),
        ("DELETE", "/servers/7") => match cloud.on_delete {
            OnDelete::Refused => (423, json!({"error": {"code": "protected", "message": "no"}})),
            OnDelete::Dropped => return None,
            OnDelete::Lost => {
                cloud.deleted = true;
                return None;
            }
            OnDelete::Deleted => {
                cloud.deleted = true;
                (200, json!({"action": {"id": 11, "status": "running", "error": null}}))
            }
            OnDelete::ActionFailed => {
                (200, json!({"action": {"id": 12, "status": "error", "error": {"message": "boom"}}}))
            }
        },
        ("GET", "/actions/11") => (200, json!({"action": {"id": 11, "status": "success", "error": null}})),
        _ => (404, json!({"error": {"code": "not_found", "message": "no"}})),
    })
}

/// A local stand-in for the API, one request per connection.
async fn fake(on_create: OnCreate) -> (String, Arc<StdMutex<Cloud>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let cloud = Arc::new(StdMutex::new(Cloud::default()));
    let shared = cloud.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = Vec::new();
            let (head, body) = loop {
                let mut chunk = [0; 4096];
                let read = stream.read(&mut chunk).await.unwrap_or(0);
                request.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&request).into_owned();
                let Some((head, body)) = text.split_once("\r\n\r\n") else {
                    continue;
                };
                let length = head
                    .lines()
                    .find_map(|line| line.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse().ok())
                    .unwrap_or(0);
                if body.len() >= length || read == 0 {
                    break (head.to_string(), body.to_string());
                }
            };
            assert!(head.contains(&format!("Bearer {TOKEN}")) || head.contains("Bearer wrong"), "{head}");
            let mut first = head.split_whitespace();
            let (method, path) = (first.next().unwrap(), first.next().unwrap());
            let reply = {
                let mut cloud = shared.lock().unwrap();
                cloud.seen.push((method.into(), path.into(), body.clone()));
                if head.contains("Bearer wrong") {
                    Some((401, json!({"error": {"code": "unauthorized", "message": "no"}})))
                } else {
                    answer(&mut cloud, on_create, method, path, &body)
                }
            };
            let Some((status, value)) = reply else {
                continue;
            };
            let value = value.to_string();
            let reply = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\
                 connection: close\r\n\r\n{value}",
                value.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
        }
    });
    (base, cloud)
}

struct Fixture {
    folder: tempfile::TempDir,
    engine: Engine,
    cloud: Arc<StdMutex<Cloud>>,
    base: String,
}

fn keyring() -> Secrets {
    let backend = Arc::new(TestBackend::default());
    porthmos_connections::secrets::SecretBackend::set(
        backend.as_ref(),
        DATA_KEY_ACCOUNT,
        &DataKey::random().unwrap().to_hex(),
    )
    .unwrap();
    Secrets::new(Some(backend))
}

async fn fixture(on_create: OnCreate, secrets: Secrets) -> Fixture {
    let folder = tempfile::tempdir().unwrap();
    std::fs::write(folder.path().join("id.pub"), format!("{KEY_LINE}\n")).unwrap();
    std::fs::write(folder.path().join("id"), "private").unwrap();
    let (base, cloud) = fake(on_create).await;
    let mut engine = Engine::new(folder.path(), secrets, Some(folder.path().to_path_buf()), &base);
    engine.poll = Duration::from_millis(1);
    Fixture { folder, engine, cloud, base }
}

type Audited = Arc<StdMutex<Vec<(Step, String)>>>;

async fn replies(engine: &Engine, command: HetznerCommand) -> Vec<Reply> {
    audited(engine, command, &Audited::default()).await
}

async fn audited(engine: &Engine, command: HetznerCommand, log: &Audited) -> Vec<Reply> {
    let got = StdMutex::new(Vec::new());
    let log = log.clone();
    let trail: AppTrail = Box::new(move |action, step, summary| {
        assert!(["hetzner.create", "hetzner.delete"].contains(&action));
        assert!(!summary.contains(TOKEN));
        log.lock().unwrap().push((step, summary.to_string()));
    });
    engine.run(command, trail, |reply| got.lock().unwrap().push(reply)).await;
    got.into_inner().unwrap()
}

fn order(setup: &Fixture) -> Order {
    Order {
        name: "web-1".into(),
        server_type: "cx23".into(),
        location: "fsn1".into(),
        image: "ubuntu-24.04".into(),
        key: setup.folder.path().join("id.pub"),
    }
}

async fn with_quote(on_create: OnCreate) -> Fixture {
    let setup = fixture(on_create, keyring()).await;
    replies(&setup.engine, HetznerCommand::SetToken { run: 1, token: Token::new(TOKEN).unwrap() }).await;
    let quoted = replies(&setup.engine, HetznerCommand::Quote { run: 2, order: order(&setup) }).await;
    assert!(matches!(quoted[..], [Reply::Quoted(Ok(_))]), "{quoted:?}");
    setup
}

fn posts(setup: &Fixture, path: &str) -> Vec<String> {
    let cloud = setup.cloud.lock().unwrap();
    cloud.seen.iter().filter(|seen| seen.0 == "POST" && seen.1 == path).map(|seen| seen.2.clone()).collect()
}

async fn create(setup: &Fixture) -> Vec<Reply> {
    replies(&setup.engine, HetznerCommand::Create { run: 3, quote: 2 }).await
}

#[tokio::test]
async fn an_accepted_token_is_kept_sealed_and_shows_what_can_be_ordered() {
    let setup = fixture(OnCreate::Created, keyring()).await;
    let got = replies(&setup.engine, HetznerCommand::SetToken { run: 1, token: Token::new(TOKEN).unwrap() }).await;
    let [Reply::Setup(found)] = &got[..] else { panic!("{got:?}") };
    assert_eq!(found.token, Some(true));
    let catalog = found.catalog.as_ref().unwrap().as_ref().unwrap();
    assert_eq!(catalog.server_types[0].locations, ["fsn1"], "an unavailable location is left out");
    assert_eq!(found.keys.len(), 1);
    let file = std::fs::read(setup.folder.path().join("hetzner-token.enc")).unwrap();
    assert!(!file.windows(6).any(|window| window == b"SECRET"));
    assert!(!format!("{got:?} {:?}", Token::new(TOKEN)).contains("SECRET"));

    let got = replies(&setup.engine, HetznerCommand::ForgetToken { run: 2 }).await;
    assert!(matches!(&got[..], [Reply::Setup(Setup { token: None, catalog: None, .. })]), "{got:?}");
    assert!(!setup.folder.path().join("hetzner-token.enc").exists());
}

#[tokio::test]
async fn a_token_the_api_refuses_is_not_kept() {
    let setup = fixture(OnCreate::Created, keyring()).await;
    let got = replies(&setup.engine, HetznerCommand::SetToken { run: 1, token: Token::new("wrong").unwrap() }).await;
    assert!(
        matches!(&got[..], [Reply::Setup(Setup { token: None, catalog: Some(Err(Refusal::BadToken)), .. })]),
        "{got:?}"
    );
    assert!(!setup.folder.path().join("hetzner-token.enc").exists());
}

#[tokio::test]
async fn without_a_keyring_the_token_stays_in_memory() {
    let setup = fixture(OnCreate::Created, Secrets::new(None)).await;
    let got = replies(&setup.engine, HetznerCommand::SetToken { run: 1, token: Token::new(TOKEN).unwrap() }).await;
    assert!(matches!(&got[..], [Reply::Setup(Setup { token: Some(false), .. })]), "{got:?}");
    assert!(!setup.folder.path().join("hetzner-token.enc").exists());
}

#[tokio::test]
async fn a_quote_prices_the_order_and_creates_nothing() {
    let setup = with_quote(OnCreate::Created).await;
    let quote = setup.engine.quote.lock().await.clone().unwrap();
    assert_eq!((quote.currency.as_str(), quote.server.monthly.as_str()), ("EUR", "4.5100"));
    assert_eq!(quote.ipv4.monthly, "0.6000");
    assert!(posts(&setup, "/servers").is_empty() && posts(&setup, "/ssh_keys").is_empty());

    let wrong = Order { location: "nbg1".into(), ..order(&setup) };
    let got = replies(&setup.engine, HetznerCommand::Quote { run: 4, order: wrong }).await;
    assert_eq!(got, [Reply::Quoted(Err(Refusal::Unavailable))]);
    assert!(setup.engine.quote.lock().await.is_none(), "the older quote is gone too");
}

#[tokio::test]
async fn a_confirmed_quote_creates_one_server_with_the_key_and_waits_for_it() {
    let setup = with_quote(OnCreate::Created).await;
    let got = create(&setup).await;
    let [Reply::Created(Ok(created)), Reply::Booted(Ok(booted))] = &got[..] else { panic!("{got:?}") };
    assert_eq!((created.ipv4.as_str(), booted.status.as_str()), ("203.0.113.9", "running"));
    assert_eq!(created.identity, Some(setup.folder.path().join("id")));
    let sent: Value = serde_json::from_str(&posts(&setup, "/servers")[0]).unwrap();
    assert_eq!(sent["ssh_keys"], json!([3]));
    assert_eq!((sent["server_type"].as_str(), sent["location"].as_str()), (Some("cx23"), Some("fsn1")));

    assert_eq!(create(&setup).await, [Reply::Created(Err(Failure::Refused(Refusal::StaleQuote)))]);
    assert_eq!(posts(&setup, "/servers").len(), 1, "a quote is used once");
}

#[tokio::test]
async fn a_key_already_in_the_project_is_not_added_again() {
    let setup = with_quote(OnCreate::Created).await;
    let other_comment = KEY_LINE.replace("me@host", "other");
    setup.cloud.lock().unwrap().keys.push(json!({"id": 5, "public_key": other_comment}));
    create(&setup).await;
    assert!(posts(&setup, "/ssh_keys").is_empty());
    assert!(posts(&setup, "/servers")[0].contains("\"ssh_keys\":[5]"));
}

#[tokio::test]
async fn a_lost_reply_finds_the_server_by_its_label_without_a_second_create() {
    let setup = with_quote(OnCreate::Lost).await;
    let got = create(&setup).await;
    assert!(matches!(&got[..], [Reply::Created(Ok(_)), Reply::Booted(Ok(_))]), "{got:?}");
    assert_eq!(posts(&setup, "/servers").len(), 1);
    let cloud = setup.cloud.lock().unwrap();
    assert!(cloud.seen.iter().any(|seen| seen.1.contains("label_selector=porthmos-request%3D")), "{:?}", cloud.seen);
}

#[tokio::test]
async fn a_lost_reply_with_no_server_found_stays_unknown() {
    let setup = with_quote(OnCreate::Dropped).await;
    let got = create(&setup).await;
    let [Reply::Created(Err(Failure::Unknown(pending)))] = &got[..] else { panic!("{got:?}") };
    let again = replies(&setup.engine, HetznerCommand::Check { run: 5, pending: pending.clone() }).await;
    assert_eq!(again, [Reply::Created(Err(Failure::Unknown(pending.clone())))]);
    assert_eq!(posts(&setup, "/servers").len(), 1);
}

#[tokio::test]
async fn a_refused_create_says_why_without_the_token() {
    let setup = with_quote(OnCreate::Refused).await;
    let got = create(&setup).await;
    let [Reply::Created(Err(Failure::Refused(Refusal::Api(why))))] = &got[..] else { panic!("{got:?}") };
    assert!(why.starts_with("uniqueness_error") && !why.contains("SECRET"), "{why}");
}

#[tokio::test]
async fn a_private_key_is_never_read_as_a_public_one() {
    let setup = fixture(OnCreate::Created, keyring()).await;
    let file = setup.folder.path().join("leak.pub");
    std::fs::write(&file, "-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n").unwrap();
    assert_eq!(keys::read(&file), Err(Refusal::BadKey));
    assert_eq!(keys::list(setup.folder.path()).len(), 1);
    assert!(Api::new(&setup.base, Token::new(TOKEN).unwrap()).is_ok());
    assert!(!valid_name("Web 1") && !valid_name("-a") && valid_name("web-1"));
}

fn steps(log: &Audited) -> Vec<Step> {
    log.lock().unwrap().iter().map(|entry| entry.0).collect()
}

#[tokio::test]
async fn a_create_is_audited_before_and_after() {
    for (on_create, after) in [(OnCreate::Created, Step::Done), (OnCreate::Refused, Step::Failed)] {
        let setup = with_quote(on_create).await;
        let log = Audited::default();
        audited(&setup.engine, HetznerCommand::Create { run: 3, quote: 2 }, &log).await;
        assert_eq!(steps(&log), [Step::Requested, after]);
        assert!(log.lock().unwrap()[0].1.starts_with("name=web-1 type=cx23 location=fsn1 image=ubuntu-24.04 request="));
        assert_eq!(setup.engine.store.pending(), None, "an answered create is not remembered");
    }
}

#[tokio::test]
async fn an_unknown_create_is_remembered_after_a_restart_and_only_looked_up() {
    let setup = with_quote(OnCreate::Dropped).await;
    let log = Audited::default();
    let got = audited(&setup.engine, HetznerCommand::Create { run: 3, quote: 2 }, &log).await;
    let [Reply::Created(Err(Failure::Unknown(pending)))] = &got[..] else { panic!("{got:?}") };
    assert_eq!(steps(&log), [Step::Requested], "the result is not known");

    let restarted = Engine::new(setup.folder.path(), Secrets::new(None), None, &setup.base);
    let got = replies(&restarted, HetznerCommand::Open { run: 1 }).await;
    let [Reply::Setup(found)] = &got[..] else { panic!("{got:?}") };
    assert_eq!(found.pending.as_ref(), Some(pending));

    setup.cloud.lock().unwrap().server = Some(server_json());
    setup.engine.run(HetznerCommand::Check { run: 5, pending: pending.clone() }, Box::new(|_, _, _| {}), |_| {}).await;
    assert_eq!(posts(&setup, "/servers").len(), 1);
    assert_eq!(restarted.store.pending(), None);
}

#[tokio::test]
async fn a_dismissed_create_is_forgotten() {
    let setup = with_quote(OnCreate::Dropped).await;
    create(&setup).await;
    assert!(setup.engine.store.pending().is_some());
    replies(&setup.engine, HetznerCommand::Dismiss { run: 4 }).await;
    assert_eq!(setup.engine.store.pending(), None);
}

#[tokio::test]
async fn the_server_list_only_reads_stops_after_its_last_page_and_never_carries_the_token() {
    let setup = fixture(OnCreate::Created, keyring()).await;
    setup.cloud.lock().unwrap().endless = true;
    let got = replies(&setup.engine, HetznerCommand::SetToken { run: 1, token: Token::new(TOKEN).unwrap() }).await;
    let [Reply::Setup(found)] = &got[..] else { panic!("{got:?}") };
    let list = found.servers.as_ref().unwrap().as_ref().unwrap();
    assert!(list.more);
    assert_eq!(list.servers.len(), 10);
    assert_eq!((list.servers[0].name.as_str(), list.servers[0].ipv4.as_str()), ("…-1", ""));
    assert!(!format!("{got:?}").contains("SECRET"));
    let cloud = setup.cloud.lock().unwrap();
    assert!(cloud.seen.iter().all(|seen| seen.0 == "GET"), "{:?}", cloud.seen);
    assert_eq!(cloud.seen.iter().filter(|seen| seen.1.starts_with("/servers?")).count(), 10);
}

/// A kept token and a shown deletion plan (run 2) for server 7.
async fn planned(on_delete: OnDelete) -> (Fixture, Deletion) {
    let setup = fixture(OnCreate::Created, keyring()).await;
    setup.cloud.lock().unwrap().on_delete = on_delete;
    replies(&setup.engine, HetznerCommand::SetToken { run: 1, token: Token::new(TOKEN).unwrap() }).await;
    let got = replies(&setup.engine, HetznerCommand::PlanDelete { run: 2, id: 7 }).await;
    let [Reply::Planned(Ok(plan))] = &got[..] else { panic!("{got:?}") };
    let plan = plan.clone();
    (setup, plan)
}

async fn delete(setup: &Fixture, typed: &str, log: &Audited) -> Vec<Reply> {
    audited(&setup.engine, HetznerCommand::Delete { run: 3, plan: 2, typed: typed.into() }, log).await
}

fn deletes(setup: &Fixture) -> Vec<String> {
    let cloud = setup.cloud.lock().unwrap();
    cloud.seen.iter().filter(|seen| seen.0 == "DELETE").map(|seen| seen.1.clone()).collect()
}

fn pending_delete(token_changed: bool) -> PendingDelete {
    PendingDelete { id: 7, name: "web-1".into(), token_changed }
}

#[tokio::test]
async fn a_deletion_plan_says_what_is_lost_and_deletes_nothing() {
    let (setup, plan) = planned(OnDelete::Deleted).await;
    let expected = Deletion {
        run: 2,
        id: 7,
        name: "web-1".into(),
        ipv4: Some(Address { ip: "203.0.113.9".into(), kept: false }),
        ipv6: Some(Address { ip: "2001:db8::/64".into(), kept: true }),
        backups_on: true,
        backups: 2,
        volumes: 0,
        floating_ips: 1,
    };
    assert_eq!(plan, expected);
    assert!(deletes(&setup).is_empty());
}

#[tokio::test]
async fn the_typed_name_deletes_that_server_once_and_is_audited() {
    let (setup, _) = planned(OnDelete::Deleted).await;
    let log = Audited::default();
    assert_eq!(delete(&setup, "web-1", &log).await, [Reply::Deleted(Ok(pending_delete(false)))]);
    assert_eq!(deletes(&setup), ["/servers/7"]);
    assert_eq!(steps(&log), [Step::Requested, Step::Done]);
    assert_eq!(log.lock().unwrap()[0].1, "server=7 name=web-1");
    assert_eq!(setup.engine.store.pending_delete(), None);
    let again = delete(&setup, "web-1", &log).await;
    assert_eq!(again, [Reply::Deleted(Err(DeleteFailure::Refused(Refusal::StaleQuote)))]);
    assert_eq!(deletes(&setup).len(), 1);
}

#[tokio::test]
async fn a_wrong_name_a_changed_server_and_protection_send_no_delete() {
    let refused = |refusal| [Reply::Deleted(Err(DeleteFailure::Refused(refusal)))];
    let log = Audited::default();
    let (setup, _) = planned(OnDelete::Deleted).await;
    assert_eq!(delete(&setup, "web-2", &log).await, refused(Refusal::Changed));

    let (changed, _) = planned(OnDelete::Deleted).await;
    changed.cloud.lock().unwrap().volumes = vec![9];
    assert_eq!(delete(&changed, "web-1", &log).await, refused(Refusal::Changed));

    let (protected, _) = planned(OnDelete::Deleted).await;
    protected.cloud.lock().unwrap().protected = true;
    assert_eq!(delete(&protected, "web-1", &log).await, refused(Refusal::Protected));
    let got = replies(&protected.engine, HetznerCommand::PlanDelete { run: 4, id: 7 }).await;
    assert_eq!(got, [Reply::Planned(Err(Refusal::Protected))]);

    assert!([setup, changed, protected].iter().all(|setup| deletes(setup).is_empty()));
    assert!(steps(&log).is_empty());
}

#[tokio::test]
async fn a_delete_the_api_refuses_or_fails_is_audited_as_failed() {
    for on_delete in [OnDelete::Refused, OnDelete::ActionFailed] {
        let (setup, _) = planned(on_delete).await;
        let log = Audited::default();
        let got = delete(&setup, "web-1", &log).await;
        assert!(matches!(&got[..], [Reply::Deleted(Err(DeleteFailure::Refused(Refusal::Api(_))))]), "{got:?}");
        assert_eq!(steps(&log), [Step::Requested, Step::Failed]);
        assert_eq!(setup.engine.store.pending_delete(), None);
    }
}

#[tokio::test]
async fn a_lost_delete_reply_is_settled_by_looking_the_server_up() {
    let (setup, _) = planned(OnDelete::Lost).await;
    let log = Audited::default();
    assert_eq!(delete(&setup, "web-1", &log).await, [Reply::Deleted(Ok(pending_delete(false)))]);
    assert_eq!(steps(&log), [Step::Requested, Step::Done]);
    assert_eq!(deletes(&setup).len(), 1);
}

#[tokio::test]
async fn an_unknown_delete_survives_a_restart_and_is_never_sent_again() {
    let (setup, _) = planned(OnDelete::Dropped).await;
    let log = Audited::default();
    let unknown = [Reply::Deleted(Err(DeleteFailure::Unknown(pending_delete(false))))];
    assert_eq!(delete(&setup, "web-1", &log).await, unknown);
    assert_eq!(steps(&log), [Step::Requested]);

    let got = replies(&setup.engine, HetznerCommand::PlanDelete { run: 4, id: 7 }).await;
    assert_eq!(got, [Reply::Planned(Err(Refusal::Unsettled))]);
    let restarted = Engine::new(setup.folder.path(), Secrets::new(None), None, &setup.base);
    let got = replies(&restarted, HetznerCommand::Open { run: 1 }).await;
    let [Reply::Setup(found)] = &got[..] else { panic!("{got:?}") };
    assert_eq!(found.pending_delete, Some(pending_delete(false)));

    setup.cloud.lock().unwrap().deleted = true;
    assert_eq!(
        replies(&setup.engine, HetznerCommand::CheckDelete { run: 5 }).await,
        [Reply::Deleted(Ok(pending_delete(false)))]
    );
    assert_eq!(deletes(&setup).len(), 1);
}

#[tokio::test]
async fn after_a_token_change_a_missing_server_proves_nothing() {
    let (setup, _) = planned(OnDelete::Dropped).await;
    delete(&setup, "web-1", &Audited::default()).await;
    replies(&setup.engine, HetznerCommand::SetToken { run: 4, token: Token::new(TOKEN).unwrap() }).await;
    setup.cloud.lock().unwrap().deleted = true;
    let got = replies(&setup.engine, HetznerCommand::CheckDelete { run: 5 }).await;
    assert_eq!(got, [Reply::Deleted(Err(DeleteFailure::Unknown(pending_delete(true))))]);
    replies(&setup.engine, HetznerCommand::DismissDelete { run: 6 }).await;
    assert_eq!(setup.engine.store.pending_delete(), None);
}
