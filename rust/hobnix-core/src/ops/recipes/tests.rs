use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::InstanceType;
use crate::system::SystemErrorKind;
use crate::system::fake::{FakeIncus, FakeRecipes};

fn recipe(name: &str, script: &str) -> RecipeFolder {
    RecipeFolder {
        name: name.to_string(),
        run_script: script.to_string(),
        package_toml: None,
    }
}

fn lines(recipes: FakeRecipes, incus: FakeIncus) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_recipes(Box::new(recipes))
    .with_incus(Box::new(incus));
    let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
    let operation = find("recipes list").expect("the operation");
    let answer = operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines");
    answer.sys_lines().to_string()
}

fn running(names: &[&str]) -> FakeIncus {
    FakeIncus::with(
        names
            .iter()
            .map(|name| crate::ops::instance::tests::instance(name, InstanceType::Container))
            .collect(),
    )
}

#[test]
fn a_recipe_is_installed_when_its_instance_is_there() {
    let recipes = FakeRecipes {
        recipes: vec![recipe(
            "arr",
            "# recipe: arr: radarr and friends\nct=${RECIPE_NAME:-radarr}\n",
        )],
        ..FakeRecipes::default()
    };
    assert_eq!(
        lines(recipes.clone(), running(&["radarr"])),
        "arr\tRadarr and friends\tradarr\tinstalled\n"
    );
    assert_eq!(
        lines(recipes, running(&[])),
        "arr\tRadarr and friends\tradarr\tnot installed\n"
    );
}

#[test]
fn a_recipe_without_a_description_or_an_instance_has_the_fixed_words() {
    let recipes = FakeRecipes {
        recipes: vec![recipe("plain", "echo hi\n")],
        ..FakeRecipes::default()
    };
    assert_eq!(
        lines(recipes, running(&[])),
        "plain\tApp recipe plain (hs recipe plain)\t-\tnot installed\n"
    );
}

#[test]
fn two_instances_of_which_one_is_there_is_partly() {
    let recipes = FakeRecipes {
        recipes: vec![recipe("pelican", "")],
        ..FakeRecipes::default()
    };
    assert_eq!(
        lines(recipes, running(&["pelican-panel"])),
        "pelican\tApp recipe pelican (hs recipe pelican)\tpelican-panel,pelican-wings\tpartly\n"
    );
}

#[test]
fn an_app_in_docker_is_the_instance_docker() {
    let mut recipes = FakeRecipes {
        recipes: vec![recipe("app", "app=${RECIPE_NAME:-app}; ct=$app\n")],
        ..FakeRecipes::default()
    };
    recipes
        .state
        .insert("recipe-app.conf".into(), "X=1\nRUNS=docker\n".into());
    assert!(lines(recipes, running(&["docker"])).ends_with("\tdocker\tinstalled\n"));
}

#[test]
fn sunshine_is_parked_and_matrix_hook_follows_its_file() {
    let mut recipes = FakeRecipes {
        recipes: vec![recipe("matrix-hook", ""), recipe("sunshine", "")],
        ..FakeRecipes::default()
    };
    let before = lines(recipes.clone(), running(&[]));
    assert!(before.contains("synapse\tnot installed\n"), "{before}");
    assert!(before.ends_with("\tparked\n"), "{before}");
    recipes.existing.push("matrix-hook".into());
    assert!(lines(recipes, running(&[])).contains("synapse\tinstalled\n"));
}

#[test]
fn an_incus_that_does_not_answer_makes_every_state_unknown() {
    let recipes = FakeRecipes {
        recipes: vec![recipe("arr", "ct=${RECIPE_NAME:-radarr}\n")],
        ..FakeRecipes::default()
    };
    let text = lines(recipes, FakeIncus::failing(SystemErrorKind::NotFound));
    assert!(text.ends_with("\tradarr\tunknown\n"), "{text}");
}
