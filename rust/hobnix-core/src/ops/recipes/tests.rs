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

mod versions {
    use super::*;

    fn toml_recipe(name: &str, package_toml: &str) -> RecipeFolder {
        RecipeFolder {
            package_toml: Some(package_toml.to_string()),
            ..recipe(name, "")
        }
    }

    fn rows(recipes: Vec<RecipeFolder>, installed: Option<&str>) -> String {
        let mut fake = FakeRecipes {
            recipes,
            ..FakeRecipes::default()
        };
        if let Some(text) = installed {
            fake.installed = Some(text.to_string());
        }
        let host = Host::with(
            Box::new(crate::system::fake::FakeSystemd::default()),
            Box::new(crate::system::fake::FakeKernel::default()),
            Box::new(crate::system::fake::FakeScripts::default()),
        )
        .with_recipes(Box::new(fake));
        let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
        let operation = find("recipes versions").expect("the operation");
        let answer = operation
            .call(&requester, &serde_json::json!({}), &host)
            .expect("lines");
        answer.sys_lines().to_string()
    }

    #[test]
    fn equal_versions_are_current_and_different_ones_need_an_update() {
        let installed = "[package.a]\napplied = \"1.0\"\n[package.b]\napplied = \"0.9\"\n";
        let recipes = vec![
            toml_recipe("a", "version = \"1.0\"\n"),
            toml_recipe("b", "version = \"1.1\"\n"),
        ];
        assert_eq!(
            rows(recipes, Some(installed)),
            "a\t1.0\t1.0\tcurrent\nb\t1.1\t0.9\tupdate\n"
        );
    }

    #[test]
    fn a_version_that_is_not_known_is_a_dash_and_the_state_unknown() {
        let recipes = vec![
            toml_recipe("none", "title = \"x\"\n"),
            toml_recipe("open", "version = \"1.0\n"),
            toml_recipe("empty", "version = \"\"\n"),
            recipe("nofile", ""),
        ];
        assert_eq!(
            rows(recipes, None),
            "none\t-\t-\tunknown\nopen\t-\t-\tunknown\nempty\t-\t-\tunknown\nnofile\t-\t-\tunknown\n"
        );
    }

    #[test]
    fn the_first_line_that_starts_with_version_counts() {
        let recipes = vec![toml_recipe(
            "a",
            "versions = \"9\"\nversion  =   \"2.0\" # x\nversion = \"3.0\"\n",
        )];
        assert_eq!(rows(recipes, None), "a\t2.0\t-\tunknown\n");
    }
}

mod steps {
    use super::*;

    fn rows(script: &str, input: &serde_json::Value) -> Result<String> {
        let host = Host::with(
            Box::new(crate::system::fake::FakeSystemd::default()),
            Box::new(crate::system::fake::FakeKernel::default()),
            Box::new(crate::system::fake::FakeScripts::default()),
        )
        .with_recipes(Box::new(FakeRecipes {
            recipes: vec![recipe("arr", script)],
            ..FakeRecipes::default()
        }));
        let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
        let operation = find("recipes steps").expect("the operation");
        operation
            .call(&requester, input, &host)
            .map(|answer| answer.sys_lines().to_string())
    }

    const SCRIPT: &str = "# step: one|First page\n# help: one|Some | text\n# step: empty|\n\
        # ask: A|a|text|||| one\n# ask: B|b|text||||one\n# ask: C|c|text|||||\n# ask: D|d|text|x|y|z|one\n\
        # step: one|again\n# step: Bad Id|x\n";

    #[test]
    fn a_step_lists_its_help_and_the_keys_asked_in_it() {
        let answer = rows(SCRIPT, &serde_json::json!({"recipe": "arr"})).expect("rows");
        assert_eq!(
            answer,
            "one\tFirst page\tSome | text\tB,D\nempty\t-\t-\t-\n"
        );
    }

    #[test]
    fn a_name_that_is_no_name_or_no_recipe_is_refused() {
        for (input, said) in [
            (
                serde_json::json!({"recipe": "A"}),
                "usage: hs sys recipes steps <recipe> [<container>]",
            ),
            (
                serde_json::json!({"recipe": "arr", "container": "X"}),
                "usage: hs sys recipes steps <recipe> [<container>]",
            ),
            (
                serde_json::json!({"recipe": "nope"}),
                "There is no recipe called 'nope'.",
            ),
        ] {
            let error = rows(SCRIPT, &input).expect_err("refused");
            assert_eq!(error.message(), said);
        }
        assert!(
            rows(
                SCRIPT,
                &serde_json::json!({"recipe": "arr", "container": ""})
            )
            .is_ok()
        );
    }
}

mod asks {
    use super::*;
    use crate::system::fake::FakeParts;

    fn rows(script: &str, docker_on: bool, state: &[(&str, &str)]) -> String {
        let mut docker = crate::ops::instance::tests::instance("docker", InstanceType::Container);
        docker.managed_by = Some("docker".to_string());
        let mut fake = FakeRecipes {
            recipes: vec![recipe("arr", script)],
            ..FakeRecipes::default()
        };
        for (file, text) in state {
            fake.state.insert((*file).to_string(), (*text).to_string());
        }
        let host = Host::with(
            Box::new(crate::system::fake::FakeSystemd::default()),
            Box::new(crate::system::fake::FakeKernel::default()),
            Box::new(crate::system::fake::FakeScripts::default()),
        )
        .with_recipes(Box::new(fake))
        .with_incus(Box::new(FakeIncus::with(if docker_on {
            vec![docker]
        } else {
            Vec::new()
        })))
        .with_parts(Box::new(FakeParts {
            built: docker_on.then(|| "docker\n".to_string()),
            ..FakeParts::default()
        }));
        let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
        let operation = find("recipes asks").expect("the operation");
        operation
            .call(&requester, &serde_json::json!({"recipe": "arr"}), &host)
            .expect("lines")
            .sys_lines()
            .to_string()
    }

    #[test]
    fn a_question_has_six_fields_and_the_form_is_the_last_row() {
        let text = rows(
            "# ask: A|a|text|d|p|w|extra\n# ask: B|b|text\n# ask: C\n",
            false,
            &[],
        );
        assert_eq!(
            text,
            "A\ta\ttext\td\tp\tw\nB\tb\ttext\t-\t-\t-\ninput\tnone\n"
        );
    }

    #[test]
    fn docker_is_offered_only_while_it_is_on() {
        let script = "# runs: lxc docker\n";
        let off = rows(script, false, &[]);
        assert_eq!(off, "input\tnone\n");
        let on = rows(script, true, &[]);
        assert!(on.contains("\tchoice:docker,lxc\tdocker\t-\t-\n"), "{on}");
    }

    #[test]
    fn an_app_that_runs_in_docker_keeps_it_when_docker_is_off() {
        let saved = [("recipe-arr.conf", "RUNS=docker\n")];
        let text = rows("# runs: lxc docker\n", false, &saved);
        assert!(
            text.contains("\tchoice:docker,lxc\tdocker\t-\t-\n"),
            "{text}"
        );
    }
}
