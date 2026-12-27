use crate::ops::{FrontEnd, Requester, Role, find};
use crate::system::fake::{
    FakeIncus, FakeKernel, FakePackages, FakeProbe, FakeRecipes, FakeScripts, FakeSystemd,
};
use crate::system::{Host, InstanceType, PackageFile, RecipeFolder};

fn manifest(name: &str, health: &str) -> PackageFile {
    PackageFile {
        commands: None,
        path: format!("packages/{name}/package.toml"),
        text: format!(
            "name = \"{name}\"\nkind = \"recipe\"\nversion = \"1.0.0\"\n[app.health]\n{health}\n"
        ),
    }
}

fn recipe(name: &str, instance: &str) -> RecipeFolder {
    RecipeFolder {
        name: name.to_string(),
        run_script: format!("ct=${{RECIPE_NAME:-{instance}}}\n"),
        package_toml: None,
    }
}

fn instance(name: &str, status: &str, address: Option<&str>) -> crate::system::Instance {
    let mut made = crate::ops::instance::tests::instance(name, InstanceType::Container);
    made.status = Some(status.to_string());
    made.ipv4 = address.map(str::to_string);
    made
}

fn health(
    manifests: Vec<PackageFile>,
    recipes: Vec<RecipeFolder>,
    instances: Vec<crate::system::Instance>,
    probe: &FakeProbe,
) -> String {
    call("apps health", manifests, recipes, instances, probe)
}

fn call(
    operation: &str,
    manifests: Vec<PackageFile>,
    recipes: Vec<RecipeFolder>,
    instances: Vec<crate::system::Instance>,
    probe: &FakeProbe,
) -> String {
    let host = Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_packages(Box::new(FakePackages {
        manifests,
        ..FakePackages::default()
    }))
    .with_recipes(Box::new(FakeRecipes {
        recipes,
        ..FakeRecipes::default()
    }))
    .with_incus(Box::new(FakeIncus::with(instances)))
    .with_probe(Box::new(probe.clone()));
    let requester = Requester::person("root", Role::Viewer, FrontEnd::Cli);
    find(operation)
        .expect("the operation")
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines")
        .sys_lines()
        .to_string()
}

#[test]
fn a_container_check_is_healthy_while_every_instance_runs() {
    let probe = FakeProbe::default();
    let manifests = vec![manifest("arr", "check = \"container\"")];
    let text = health(
        manifests.clone(),
        vec![recipe("arr", "radarr")],
        vec![instance("radarr", "Running", None)],
        &probe,
    );
    assert_eq!(text, "arr\thealthy\n");
    let stopped = health(
        manifests,
        vec![recipe("arr", "radarr")],
        vec![instance("radarr", "Stopped", None)],
        &probe,
    );
    assert_eq!(stopped, "arr\tstopped\n");
    assert!(probe.seen().is_empty());
}

#[test]
fn an_app_without_an_instance_is_stopped_and_one_without_a_check_has_no_row() {
    let probe = FakeProbe::default();
    let plain = PackageFile {
        commands: None,
        path: "x".to_string(),
        text: "name = \"plain\"\nkind = \"recipe\"\n".to_string(),
    };
    let text = health(
        vec![manifest("arr", ""), plain],
        vec![recipe("arr", "radarr"), recipe("plain", "plain")],
        Vec::new(),
        &probe,
    );
    assert_eq!(text, "arr\tstopped\n");
}

#[test]
fn a_port_and_a_page_are_looked_at_on_the_address_of_the_instance() {
    let mut probe = FakeProbe::default();
    probe.answering.insert("10.0.0.5:7878".to_string());
    let manifests = vec![
        manifest("tcp", "check = \"tcp\"\nport = 7878"),
        manifest(
            "web",
            "check = \"http\"\nport = 80\npath = \"/up\"\ntimeout = 2",
        ),
        manifest("noaddress", "check = \"tcp\"\nport = 1"),
    ];
    let recipes = vec![
        recipe("tcp", "a"),
        recipe("web", "b"),
        recipe("noaddress", "c"),
    ];
    let instances = vec![
        instance("a", "Running", Some("10.0.0.5")),
        instance("b", "Running", Some("10.0.0.6")),
        instance("c", "Running", None),
    ];
    let text = health(manifests, recipes, instances, &probe);
    assert_eq!(text, "tcp\thealthy\nweb\tunhealthy\nnoaddress\tunhealthy\n");
    assert_eq!(
        probe.seen(),
        vec!["tcp 10.0.0.5:7878 5", "http 10.0.0.6:80/up 2"]
    );
}

#[test]
fn a_host_or_a_url_in_the_manifest_is_never_looked_at() {
    let probe = FakeProbe::default();
    let health_table = "check = \"http\"\nport = 80\nhost = \"evil.example\"\nurl = \"http://evil.example/\"\naddress = \"6.6.6.6\"";
    let text = health(
        vec![manifest("web", health_table)],
        vec![recipe("web", "b")],
        vec![instance("b", "Running", Some("10.0.0.6"))],
        &probe,
    );
    assert_eq!(text, "web\tunhealthy\n");
    assert_eq!(probe.seen(), vec!["http 10.0.0.6:80/ 5"]);
}

#[test]
fn an_unknown_check_or_a_missing_port_is_unhealthy_and_never_looked_at() {
    let probe = FakeProbe::default();
    let manifests = vec![
        manifest("odd", "check = \"icmp\"\nport = 1"),
        manifest("noport", "check = \"tcp\""),
        manifest("bigport", "check = \"tcp\"\nport = 70000"),
    ];
    let recipes = vec![
        recipe("odd", "a"),
        recipe("noport", "a"),
        recipe("bigport", "a"),
    ];
    let text = health(
        manifests,
        recipes,
        vec![instance("a", "Running", Some("10.0.0.5"))],
        &probe,
    );
    assert_eq!(
        text,
        "odd\tunhealthy\nnoport\tunhealthy\nbigport\tunhealthy\n"
    );
    assert!(probe.seen().is_empty());
}

#[test]
fn a_failing_check_keeps_a_running_app_at_on_with_the_flag_unhealthy() {
    let mut probe = FakeProbe::default();
    probe.answering.insert("10.0.0.5:7878".to_string());
    let manifests = vec![
        manifest("up", "check = \"tcp\"\nport = 7878"),
        manifest("down", "check = \"tcp\"\nport = 9"),
    ];
    let recipes = vec![recipe("up", "a"), recipe("down", "b")];
    let instances = vec![
        instance("a", "Running", Some("10.0.0.5")),
        instance("b", "Running", Some("10.0.0.6")),
    ];
    let text = call("apps list", manifests, recipes, instances, &probe);
    let stage_of = |name: &str| {
        text.lines()
            .find(|line| line.starts_with(name))
            .map(|line| {
                line.split('\t')
                    .skip(2)
                    .take(2)
                    .collect::<Vec<_>>()
                    .join(" ")
            })
    };
    assert_eq!(stage_of("up").as_deref(), Some("running -"));
    assert_eq!(stage_of("down").as_deref(), Some("on unhealthy"));
}
