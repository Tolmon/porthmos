use super::*;

fn facts(f: impl FnOnce(&mut Facts)) -> Option<Pick> {
    let mut facts = Facts::default();
    f(&mut facts);
    pick(facts)
}

#[test]
fn a_page_with_nothing_wrong_shows_its_content() {
    assert_eq!(pick(Facts::default()), None);
}

#[test]
fn loading_beats_everything_else() {
    let all = Facts { loading: true, unreachable: true, error: true, empty: true };
    assert_eq!(pick(all), Some(Pick::Loading));
}

#[test]
fn the_order_is_loading_unreachable_error_empty() {
    let mut f = Facts { unreachable: true, error: true, empty: true, ..Facts::default() };
    assert_eq!(pick(f), Some(Pick::Unreachable));
    f.unreachable = false;
    assert_eq!(pick(f), Some(Pick::Error));
    f.error = false;
    assert_eq!(pick(f), Some(Pick::Empty));
}

#[test]
fn each_alone_picks_itself() {
    assert_eq!(facts(|f| f.empty = true), Some(Pick::Empty));
}

#[test]
fn an_error_strip_has_no_coloured_edge_but_the_other_banners_do() {
    assert!(!Kind::Error.has_edge());
    for kind in [Kind::Empty, Kind::Unreachable, Kind::Warning, Kind::Info] {
        assert!(kind.has_edge());
    }
}

#[test]
fn a_greyed_action_has_no_message() {
    let action = Action::<u8>::primary("Retry", None).hint("Waiting for the first data.");
    assert!(action.press.is_none());
    assert_eq!(action.hint.as_deref(), Some("Waiting for the first data."));
}

#[test]
fn two_banners_are_shown_unreachable_first_and_the_rest_are_counted() {
    let kinds = vec![Kind::Warning, Kind::Info, Kind::Unreachable];
    assert_eq!(stack(kinds, |kind| *kind), (vec![Kind::Unreachable, Kind::Warning], 1));
    let two = vec![Kind::Warning, Kind::Unreachable];
    assert_eq!(stack(two, |kind| *kind), (vec![Kind::Unreachable, Kind::Warning], 0));
}
