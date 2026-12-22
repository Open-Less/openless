use super::*;
use crate::ime_pro::{Clock, Config, Snippet};

fn publish(d: &mut Driver, input: &str, primary: bool, rows: &[&str]) -> (Id, usize) {
    let response = d.send(Command::PlanHostCandidates {
        scope: d.bridge.controller.transaction.scope().into(),
        input: input.into(),
        english: false,
    });
    ok(&response);
    let (ticket, count) = response
        .events
        .iter()
        .find_map(|event| match event {
            Event::ProPlanned {
                ticket, queries, ..
            } => Some((*ticket, queries.len())),
            _ => None,
        })
        .unwrap();
    let results = (0..if primary { 1 } else { count })
        .map(|_| rows.iter().map(|s| (*s).to_owned()).collect())
        .collect();
    let clock = Clock {
        year: 2026,
        month: 1,
        day: 1,
        hour: 12,
        minute: 0,
    };
    let command = if primary {
        Command::PublishPrimary {
            ticket,
            results,
            evidence: vec![],
            clock,
        }
    } else {
        Command::PublishPro {
            ticket,
            results,
            evidence: vec![],
            clock,
        }
    };
    ok(&d.send(command));
    (ticket, count)
}

#[test]
fn exact_shortcut_is_second_with_or_without_decoder_and_t9() {
    for platform in [Platform::Android, Platform::Harmony] {
        for t9 in [false, true] {
            for rows in [vec![], vec!["普通候选", "123@example.com"]] {
                let mut d = Driver::new(platform);
                d.refresh("");
                ok(&d.send(Command::ConfigurePro {
                    config: Config {
                        t9,
                        snippets: vec![Snippet {
                            trigger: "234".into(),
                            template: "123@example.com".into(),
                            ..Snippet::default()
                        }],
                        ..Config::default()
                    },
                }));
                d.refresh("234");
                publish(&mut d, "234", false, &rows);
                let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
                assert_eq!(snapshot.candidates()[1].text(), "123@example.com");
                assert_eq!(
                    snapshot
                        .candidates()
                        .iter()
                        .filter(|c| c.text() == "123@example.com")
                        .count(),
                    1
                );
                assert_eq!(snapshot.candidates()[1].consume_range(), 0..3);
            }
        }
    }
}

#[test]
fn shortcut_second_row_survives_primary_and_supplemental_publication() {
    let mut d = Driver::new(Platform::Android);
    d.refresh("");
    ok(&d.send(Command::ConfigurePro {
        config: Config {
            snippets: vec![Snippet {
                trigger: "nihao".into(),
                template: "123@example.com".into(),
                ..Snippet::default()
            }],
            ..Config::default()
        },
    }));
    d.refresh("nihao");
    let (ticket, count) = publish(&mut d, "nihao", true, &["你好", "您好"]);
    let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
    assert_eq!(snapshot.candidates()[1].text(), "123@example.com");
    let identity = snapshot.candidates()[1].id();
    let revision = snapshot.candidate_revision();
    ok(&d.send(Command::PublishPro {
        ticket,
        results: (0..count).map(|_| vec!["新候选".into()]).collect(),
        evidence: vec![],
        clock: Clock {
            year: 2026,
            month: 1,
            day: 1,
            hour: 12,
            minute: 0,
        },
    }));
    let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
    assert_eq!(snapshot.candidates()[1].text(), "123@example.com");
    assert_eq!(snapshot.candidates()[1].id(), identity);
    assert_eq!(snapshot.candidate_revision(), revision);
}

#[test]
fn modes_publish_local_candidates_through_the_main_route() {
    for (input, expected) in [
        ("uhspn", "木"),
        ("u1234", "木"),
        ("v12", "十二"),
        ("v(2+3)*4", "20"),
    ] {
        let mut d = Driver::new(Platform::Android);
        d.refresh("");
        ok(&d.send(Command::ConfigurePro {
            config: Config {
                u_mode: true,
                v_mode: true,
                ..Config::default()
            },
        }));
        d.refresh(input);
        publish(&mut d, input, false, &[]);
        let snapshot = d.bridge.controller.transaction.snapshot().unwrap();
        assert_eq!(snapshot.candidates()[0].text(), expected);
        assert_eq!(
            snapshot.candidates()[0].consume_range(),
            0..input.chars().count()
        );
    }
}
