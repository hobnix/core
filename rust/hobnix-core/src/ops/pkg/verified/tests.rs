use super::*;
use serde_json::json;

#[test]
fn the_range_of_core_levels_decides_what_can_be_had() {
    let misfit = |entry| core_misfit("a", &entry, 5);
    assert_eq!(misfit(json!({"requires_core": ">=5"})), None);
    assert_eq!(
        misfit(json!({"requires_core": ">=1", "requires_core_max": 5})),
        None
    );
    assert_eq!(
        misfit(json!({"requires_core": ">=1", "requires_core_max": null})),
        None
    );
    assert!(
        misfit(json!({"requires_core": ">=6"}))
            .unwrap()
            .contains("newer core")
    );
    assert!(
        misfit(json!({"requires_core": ">=1", "requires_core_max": 4}))
            .unwrap()
            .contains("does not support this core yet")
    );
    for wrong in [
        json!({}),
        json!({"requires_core": "5"}),
        json!({"requires_core": ">=2", "requires_core_max": 1}),
        json!({"requires_core": ">=1", "requires_core_max": "9"}),
    ] {
        assert!(
            misfit(wrong)
                .unwrap()
                .contains("requires_core must look like")
        );
    }
}
