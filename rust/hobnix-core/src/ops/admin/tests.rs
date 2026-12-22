use super::{AdminPlan, AdminPlanInput, AdminRefusal};
use crate::ops::Read;
use crate::system::Host;
use crate::system::fake::{FakeAdmin, FakeKernel, FakeScripts, FakeSystemd};

fn host(admin: FakeAdmin) -> Host {
    Host::with(
        Box::new(FakeSystemd::default()),
        Box::new(FakeKernel::default()),
        Box::new(FakeScripts::default()),
    )
    .with_admin(Box::new(admin))
}

fn input(action: &str, seconds: Option<&str>) -> AdminPlanInput {
    AdminPlanInput {
        action: action.to_string(),
        seconds: seconds.map(str::to_string),
    }
}

fn code_of(error: &crate::Error) -> Option<&'static str> {
    std::error::Error::source(error)
        .and_then(|cause| cause.downcast_ref::<AdminRefusal>())
        .map(|refusal| refusal.code())
}

fn lines(admin: FakeAdmin, action: &str, seconds: Option<&str>) -> crate::Result<String> {
    AdminPlan::read(&input(action, seconds), &host(admin))
        .map(|answer| crate::ops::SysLines::sys_lines(&answer))
}

#[test]
fn a_test_push_needs_an_address_and_a_cache_move_needs_snapraid_and_a_mounted_cache() {
    let no_address = lines(FakeAdmin::default(), "test-push", None).expect_err("refused");
    assert_eq!(code_of(&no_address), Some("admin.no-push-address"));
    let with_address = FakeAdmin {
        has_push_address: true,
        ..FakeAdmin::default()
    };
    assert!(
        lines(with_address, "test-push", None)
            .expect("plan")
            .starts_with("status\tok\nheading\tsend a test push message\n")
    );
    let zfs = lines(FakeAdmin::default(), "cache-mover", None).expect_err("refused");
    assert_eq!(code_of(&zfs), Some("admin.not-snapraid"));
    let unmounted = FakeAdmin {
        bulk_type: "snapraid".to_string(),
        ..FakeAdmin::default()
    };
    let unmounted_error = lines(unmounted.clone(), "cache-mover", None).expect_err("refused");
    assert_eq!(code_of(&unmounted_error), Some("admin.no-cache"));
    let mounted = FakeAdmin {
        is_cache_mounted: true,
        ..unmounted
    };
    let plan = lines(mounted, "cache-mover", None).expect("plan");
    assert!(plan.ends_with("command\ths cache-mover --now\nlong\tyes\n"));
}

#[test]
fn the_fans_need_seconds_from_3_to_30_and_a_controller_and_the_seconds_are_written_as_typed() {
    let fans = FakeAdmin {
        has_fan_controller: true,
        ..FakeAdmin::default()
    };
    for bad in ["2", "31", "abc", "", "100", "-5", "3x"] {
        let error = lines(fans.clone(), "fans-clean", Some(bad)).expect_err("refused");
        assert_eq!(code_of(&error), Some("admin.seconds-invalid"), "{bad}");
    }
    let plan = lines(fans.clone(), "fans-clean", Some("08")).expect("plan");
    assert!(plan.contains("heading\trun the fans at full speed for 08 seconds\n"));
    assert!(
        plan.contains("step\tset every fan to 100 % for 08 seconds, then back exactly as it was\n")
    );
    assert!(
        lines(fans.clone(), "fans-clean", None)
            .expect("plan")
            .contains("for 8 seconds")
    );
    let none = lines(FakeAdmin::default(), "fans-clean", Some("30")).expect_err("refused");
    assert_eq!(code_of(&none), Some("admin.no-fan-controller"));
    assert!(lines(fans, "fans-clean", Some("3")).is_ok());
}

#[test]
fn pin_macs_has_a_fixed_plan_and_an_unknown_action_is_refused() {
    let plan = lines(FakeAdmin::default(), "pin-macs", None).expect("plan");
    assert!(plan.ends_with("command\ths mac\nlong\tno\n"));
    assert!(lines(FakeAdmin::default(), "frobnicate", None).is_err());
}
