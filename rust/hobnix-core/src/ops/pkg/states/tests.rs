use super::*;

fn row(text: &str) -> Row {
    text.split('\t').map(str::to_string).collect()
}

fn states_of(name: &str, facts: &Facts<'_>, running: &[(&str, &str)]) -> Vec<String> {
    let running = running
        .iter()
        .map(|(instance, state)| (instance.to_string(), state.to_string()))
        .collect();
    row_of(name, facts, &running, false)
        .trim_end()
        .split('\t')
        .map(str::to_string)
        .collect()
}

#[test]
fn a_part_that_is_on_is_running_unless_the_next_rebuild_changes_it() {
    let part = row("metrics\ton\tcapability\t-\t-\tMetrics");
    let facts = |pending| Facts {
        market: None,
        part: Some(&part),
        recipe: None,
        pending,
    };
    assert_eq!(states_of("metrics", &facts(false), &[])[2], "running");
    let waiting = states_of("metrics", &facts(true), &[]);
    assert_eq!(
        (waiting[2].as_str(), waiting[3].as_str()),
        ("on", "pending")
    );
}

#[test]
fn an_app_with_a_stopped_instance_is_on_and_flagged() {
    let recipe = row("arr\tdesc\tradarr,sonarr\tinstalled");
    let facts = Facts {
        market: None,
        part: None,
        recipe: Some(&recipe),
        pending: false,
    };
    let fields = states_of(
        "arr",
        &facts,
        &[("radarr", "running"), ("sonarr", "stopped")],
    );
    assert_eq!(fields[2], "on");
    assert_eq!(fields[3], "stopped");
    assert_eq!(fields[7], "radarr,sonarr");
    let all = states_of(
        "arr",
        &facts,
        &[("radarr", "running"), ("sonarr", "running")],
    );
    assert_eq!(all[2], "running");
}

#[test]
fn without_an_answer_from_incus_the_recipe_list_decides() {
    let recipe = row("arr\tdesc\tradarr\tinstalled");
    let facts = Facts {
        market: None,
        part: None,
        recipe: Some(&recipe),
        pending: false,
    };
    let fields = states_of("arr", &facts, &[]);
    assert_eq!((fields[2].as_str(), fields[7].as_str()), ("on", "radarr"));
}

#[test]
fn the_flags_come_in_a_fixed_order_and_the_title_falls_back() {
    let market = row("x\trecipe\tofficial\t2.0.0\t1.0.0\tupdate\tno\tgeneric\t-");
    let recipe = row("x\tfrom the recipe\t-\t-");
    let facts = Facts {
        market: Some(&market),
        part: None,
        recipe: Some(&recipe),
        pending: false,
    };
    let fields = states_of("x", &facts, &[]);
    assert_eq!(fields[3], "update");
    assert_eq!(fields[8], "from the recipe");
}

#[test]
fn a_later_line_of_the_same_name_wins_and_blank_lines_are_left_out() {
    let rows = keyed("a\t1\n\n   \na\t2\r\nb\t3\n");
    assert_eq!(
        rows.get("a").map(|row| row.join(",")),
        Some("a,2".to_string())
    );
    assert_eq!(rows.len(), 2);
}
