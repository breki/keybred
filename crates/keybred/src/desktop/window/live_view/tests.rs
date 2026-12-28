use super::activity::WaitSeries;
use super::*;

#[test]
fn timestamps_use_local_day_and_historical_offset_without_displaying_the_zone()
{
    let clock = TranscriptClock {
        zone: TimeZone::posix("EST5EDT,M3.2.0,M11.1.0").unwrap(),
        today: "2026-07-01".parse().unwrap(),
    };
    let label = |date: &str| clock.label(date.parse().unwrap());
    assert_eq!(
        label("2026-01-02T03:04:05Z").as_str(),
        "2026-01-01 22:04:05",
    );
    assert_eq!(label("2026-07-02T03:04:05Z").as_str(), "23:04:05",);
}

#[test]
fn older_history_preserves_the_initial_top_row() {
    let list = ListState::new(200, ListAlignment::Top, px(240.));
    prepend_rows(&list, 100);
    assert_eq!(list.logical_scroll_top().item_ix, 100);
}

#[test]
fn balloon_timestamps_use_only_the_last_block_and_skip_matching_seconds() {
    let rows = [
        (0, "2026-07-01T22:04:05.001Z"),
        (0, "2026-07-01T22:04:05.001Z"),
        (1, "2026-07-01T22:04:05.999Z"),
        (2, "2026-07-01T22:04:06Z"),
        (3, "1969-12-31T23:59:59.999Z"),
        (4, "1970-01-01T00:00:00.001Z"),
    ]
    .map(|(message, time)| Row {
        role: Role::Assistant,
        message,
        first: true,
        timestamp: Some(time.parse().unwrap()),
        block: Block::default(),
        activity: None,
        voice_expanded: false,
    });
    assert_eq!(balloon_timestamp(&rows, 0, 0), None);
    assert_eq!(balloon_timestamp(&rows, 1, 0), rows[1].timestamp);
    assert_eq!(balloon_timestamp(&rows, 2, 0), None);
    assert_eq!(balloon_timestamp(&rows, 2, 2), rows[2].timestamp);
    assert_eq!(balloon_timestamp(&rows, 3, 0), rows[3].timestamp);
    assert_eq!(balloon_timestamp(&rows, 4, 0), rows[4].timestamp);
    assert_eq!(balloon_timestamp(&rows, 5, 0), rows[5].timestamp);
}

#[test]
fn balloon_types_have_distinct_colors_in_both_themes() {
    use crate::preferences::ThemePreference;
    for theme in [ThemePreference::Light, ThemePreference::Dark] {
        let colors = UiColors::resolve(theme, gpui::WindowAppearance::Dark);
        let user = balloon_background(Role::User, None, false, colors);
        let agent = balloon_background(Role::Assistant, None, false, colors);
        let tool = balloon_background(
            Role::Assistant,
            Some(&Activity::default()),
            false,
            colors,
        );
        assert_ne!(user, agent);
        assert_ne!(agent, tool);
        assert_ne!(user, tool);
        let activity_colors: std::collections::BTreeSet<_> = [
            ToolKind::Batch,
            ToolKind::Command,
            ToolKind::TerminalInteraction,
            ToolKind::Edit,
            ToolKind::Other,
        ]
        .into_iter()
        .map(|kind| {
            let mut activity = Activity::default();
            activity.kind = kind;
            let normal = balloon_background(
                Role::Assistant,
                Some(&activity),
                false,
                colors,
            );
            let selected = balloon_background(
                Role::Assistant,
                Some(&activity),
                true,
                colors,
            );
            assert_ne!(normal, selected);
            normal
        })
        .collect();
        assert_eq!(activity_colors.len(), 5);
    }
}

#[test]
fn activity_footer_omits_the_separator_when_the_timestamp_is_hidden() {
    let footer = |time: Option<&str>, stamp: Option<&str>| {
        activity_footer(
            time.map(str::to_owned),
            stamp.map(|stamp| stamp.to_owned().into()),
        )
        .map(|text| text.to_string())
    };
    assert_eq!(
        footer(Some("Wall time: 0 s"), Some("14:12:07")).as_deref(),
        Some("Wall time: 0 s | 14:12:07")
    );
    assert_eq!(
        footer(Some("Wall time: 0 s"), None).as_deref(),
        Some("Wall time: 0 s")
    );
    assert_eq!(footer(None, Some("14:12:07")).as_deref(), Some("14:12:07"));
    assert_eq!(footer(None, None), None);
}

#[test]
fn expanded_batch_copy_includes_call_details_and_visible_wait_checks() {
    let mut activity = Activity::default();
    activity.title = "Run tools".into();
    activity.kind = ToolKind::Batch;
    activity.batch = Batch::parse(
        r#"text(await tools.exec_command({cmd:"one"})); text(await tools.exec_command({cmd:"two"}))"#,
    );
    activity.expanded = true;
    activity.result = Some(ToolResult {
        batch: vec![
            BatchResult {
                output: "First output".into(),
                exit: Some(1),
            },
            BatchResult {
                output: "Second output".into(),
                exit: Some(0),
            },
        ],
        ..ToolResult::default()
    });
    let mut copied = String::new();
    activity.append_clipboard(&mut copied);
    for value in [
        "one",
        "two",
        "Exit 1",
        "Exit 0",
        "First output",
        "Second output",
    ] {
        assert!(copied.contains(value), "missing {value:?} in {copied:?}");
    }
    let mut wait_text = String::new();
    let mut activity = Activity::default();
    activity.wait = Some(WaitSeries {
        target: "cell".into(),
        earlier: vec![ToolResult {
            output: "Earlier progress".into(),
            ..ToolResult::default()
        }],
    });
    activity.append_clipboard(&mut wait_text);
    assert!(wait_text.contains("Earlier progress"));
}
