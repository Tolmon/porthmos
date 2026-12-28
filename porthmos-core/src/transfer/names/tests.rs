use super::*;

#[test]
fn the_notice_counts_the_names_and_gives_one_example() {
    let renamed = vec![
        Renamed { from: "a:b.txt".into(), to: "a_b.txt".into() },
        Renamed { from: "CON".into(), to: "_CON".into() },
    ];

    assert_eq!(
        renamed_notice(&renamed),
        "Renamed 2 names the destination can't store, e.g. \"a:b.txt\" to \"a_b.txt\""
    );
    assert_eq!(
        renamed_notice(&renamed[..1]),
        "Renamed 1 name the destination can't store, e.g. \"a:b.txt\" to \"a_b.txt\""
    );
}
