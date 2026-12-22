use super::{TokenPlan, TokenPlanInput, TokenRefusal};
use crate::ops::{Read, SysLines};
use crate::system::Host;
use crate::system::fake::{FakeKernel, FakeMachine, FakeScripts, FakeSystemd, FakeTokens};

fn host(tokens: FakeTokens) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_machine(Box::new(FakeMachine::default()))
    .with_tokens(Box::new(tokens))
}

fn input(action: &str, name: &str, by: Option<&str>, cap: Option<&str>) -> TokenPlanInput {
    TokenPlanInput {
        action: action.to_string(),
        name: name.to_string(),
        role: None,
        days: None,
        by: by.map(str::to_string),
        cap: cap.map(str::to_string),
    }
}

fn run(tokens: FakeTokens, asked: &TokenPlanInput) -> crate::Result<String> {
    TokenPlan::read(asked, &host(tokens)).map(|lines| lines.sys_lines())
}

fn code_of(error: &crate::Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<TokenRefusal>())
        .map(|refusal| refusal.code())
}

#[test]
fn who_asks_and_the_days_are_checked_before_the_store_is_asked() {
    let tokens = FakeTokens::default();
    let missing =
        run(tokens.clone(), &input("create", "n", None, Some("admin"))).expect_err("refused");
    assert_eq!(code_of(&missing), Some("token.caller-missing"));
    let no_role = run(
        tokens.clone(),
        &input("create", "n", Some("anna"), Some("")),
    )
    .expect_err("refused");
    assert_eq!(code_of(&no_role), Some("token.caller-missing"));
    let unknown = run(
        tokens.clone(),
        &input("create", "n", Some("anna"), Some("boss")),
    )
    .expect_err("refused");
    assert_eq!(code_of(&unknown), Some("token.role-unknown"));
    for bad in ["", "x", "-1", "1.5", "9 9"] {
        let mut asked = input("create", "n", Some("anna"), Some("admin"));
        asked.days = Some(bad.to_string());
        let error = run(tokens.clone(), &asked).expect_err("refused");
        assert_eq!(code_of(&error), Some("token.days-invalid"), "{bad}");
    }
    assert!(tokens.asked.calls().is_empty(), "the store was not asked");
}

#[test]
fn a_create_asks_the_store_with_the_realm_of_the_owner_and_prints_the_plan() {
    let tokens = FakeTokens::default();
    let asked = tokens.asked.clone();
    let lines = run(
        tokens,
        &input("create", "dash", Some("anna"), Some("viewer")),
    )
    .expect("plan");
    assert_eq!(
        lines,
        "status\tok\nheading\tcreate the API token dash\nstep\tmake a token for anna with the role viewer that ends in 90 days; only its hash is stored in /var/lib/hs/api-tokens.json\nnote\tThe token is shown once, right after this step. A token cannot create tokens or use users, secrets or unlock.\ncommand\ths token create dash --role viewer --days 90\nlong\tno\n"
    );
    assert_eq!(asked.calls(), ["dash anna domain viewer 90 viewer"]);
}

#[test]
fn a_problem_of_the_store_is_the_reason_and_a_huge_number_of_days_is_out_of_range_not_a_wrong_word()
{
    let tokens = FakeTokens {
        problem: Some("The days are 1 to 365.".to_string()),
        ..FakeTokens::default()
    };
    let asked = tokens.asked.clone();
    let mut huge = input("create", "n", Some("anna"), Some("admin"));
    huge.days = Some("9".repeat(40));
    let error = run(tokens, &huge).expect_err("refused");
    assert_eq!(error.message(), "The days are 1 to 365.");
    assert_eq!(code_of(&error), Some("token.invalid"));
    assert!(asked.calls()[0].contains(&i64::MAX.to_string()));
}

#[test]
fn a_revoke_is_for_an_owner_or_the_admin_and_names_the_token_to_type() {
    let mut tokens = FakeTokens::default();
    tokens.owners.insert("dash".to_string(), "anna".to_string());
    let lines = run(
        tokens.clone(),
        &input("revoke", "dash", Some("anna"), Some("viewer")),
    )
    .expect("plan");
    assert!(
        lines.contains(
            "step\tremove the token dash (owner anna) from /var/lib/hs/api-tokens.json\n"
        )
    );
    assert!(lines.ends_with("confirm_name\tdash\nlong\tno\n"));
    let admin = run(
        tokens.clone(),
        &input("revoke", "dash", Some("root"), Some("admin")),
    );
    assert!(admin.is_ok());
    let other = run(
        tokens.clone(),
        &input("revoke", "dash", Some("bob"), Some("app-manager")),
    )
    .expect_err("refused");
    assert_eq!(code_of(&other), Some("token.not-found"));
    let none = run(
        tokens,
        &input("revoke", "gone", Some("anna"), Some("admin")),
    )
    .expect_err("refused");
    assert_eq!(code_of(&none), Some("token.not-found"));
}
