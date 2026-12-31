use porthmos_vfs::{ErrorKind, testing::FakeFs};

use crate::{Answer, Prompter, Protocol, Question, Target, testing::FakeProtocol};

struct Scripted(Option<Answer>);

#[porthmos_vfs::async_trait]
impl Prompter for Scripted {
    async fn ask(&mut self, _question: Question) -> Option<Answer> {
        self.0.take()
    }
}

fn target(password: Option<&str>) -> Target {
    Target {
        name: "srv".into(),
        host: "h".into(),
        port: 2222,
        username: "u".into(),
        password: password.map(str::to_string),
        options: Default::default(),
    }
}

#[tokio::test]
async fn fake_protocol_asks_for_a_missing_password_and_reports_cancel() {
    let protocol = FakeProtocol::new(FakeFs::new()).requiring_password("s3cret");
    let error = protocol.connect(&target(None), &mut Scripted(None)).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::Cancelled);
}

#[tokio::test]
async fn fake_protocol_rejects_a_wrong_password() {
    let protocol = FakeProtocol::new(FakeFs::new()).requiring_password("s3cret");
    let answer = Some(Answer::Password("nope".into()));
    let error = protocol.connect(&target(None), &mut Scripted(answer)).await.err().unwrap();
    assert_eq!(error.kind(), ErrorKind::AuthRejected);
}

#[tokio::test]
async fn fake_protocol_accepts_a_saved_password_without_asking() {
    let protocol = FakeProtocol::new(FakeFs::new()).requiring_password("s3cret");
    assert!(protocol.connect(&target(Some("s3cret")), &mut Scripted(None)).await.is_ok());
}

#[test]
fn a_fake_protocol_can_take_another_id_and_form() {
    let mut form = crate::ConnectionForm::standard(21);
    form.host.label = "Server";
    let protocol = FakeProtocol::new(FakeFs::new()).with_id("ftp").with_form(form.clone());

    assert_eq!(protocol.id(), "ftp");
    assert_eq!(protocol.connection_form(), form);
}

#[tokio::test]
async fn the_fake_protocol_remembers_the_target_it_was_given() {
    let protocol = FakeProtocol::new(FakeFs::new());
    assert!(protocol.seen_target().is_none());

    protocol.connect(&target(Some("pw")), &mut Scripted(None)).await.unwrap();

    assert_eq!(protocol.seen_target().and_then(|seen| seen.password).as_deref(), Some("pw"));
}

#[test]
fn with_discovered_targets_are_returned_by_discover() {
    let protocol = FakeProtocol::new(FakeFs::new()).with_discovered(vec![target(None)]);

    let names: Vec<String> =
        protocol.discover(&porthmos_vfs::Environment::default()).unwrap().into_iter().map(|found| found.name).collect();

    assert_eq!(names, vec![target(None).name]);
}

#[tokio::test]
async fn a_declined_trust_question_cancels_the_fake_connect() {
    struct Declining(Vec<Question>);
    #[porthmos_vfs::async_trait]
    impl Prompter for Declining {
        async fn ask(&mut self, question: Question) -> Option<Answer> {
            self.0.push(question);
            None
        }
    }
    let target = Target {
        name: "t".into(),
        host: "h".into(),
        port: 22,
        username: "u".into(),
        password: None,
        options: Default::default(),
    };
    let mut prompter = Declining(Vec::new());

    let host_key = FakeProtocol::new(FakeFs::new()).asking_to_trust_host_key("ssh-ed25519", "SHA256:abc");
    assert_eq!(host_key.connect(&target, &mut prompter).await.err().unwrap().kind(), ErrorKind::Cancelled);
    let certificate = FakeProtocol::new(FakeFs::new()).asking_to_trust_certificate("AA:BB", "CN=x");
    assert_eq!(certificate.connect(&target, &mut prompter).await.err().unwrap().kind(), ErrorKind::Cancelled);

    assert!(matches!(prompter.0[0], Question::TrustHostKey { .. }));
    assert!(matches!(prompter.0[1], Question::TrustCertificate { .. }));
}

#[tokio::test]
async fn failing_with_uses_the_given_kind() {
    let protocol = FakeProtocol::new(FakeFs::new()).failing_with(ErrorKind::AuthRejected, "no");
    let target = Target {
        name: "t".into(),
        host: "h".into(),
        port: 22,
        username: "u".into(),
        password: None,
        options: Default::default(),
    };
    struct Never;
    #[porthmos_vfs::async_trait]
    impl Prompter for Never {
        async fn ask(&mut self, _: Question) -> Option<Answer> {
            None
        }
    }

    assert_eq!(protocol.connect(&target, &mut Never).await.err().unwrap().kind(), ErrorKind::AuthRejected);
}
