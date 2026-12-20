use super::*;
use crate::ops::{FrontEnd, Requester, find};
use crate::system::fake::FakeSensors;

fn chip(name: &str, readings: &[(ReadingKind, &str, &str, &str)]) -> Chip {
    Chip {
        name: name.to_string(),
        readings: readings
            .iter()
            .map(|(kind, id, value, label)| Reading {
                kind: *kind,
                id: (*id).to_string(),
                value: (*value).to_string(),
                label: (*label).to_string(),
            })
            .collect(),
    }
}

fn lines(sensors: FakeSensors) -> String {
    let host = Host::with(
        Box::new(crate::system::fake::FakeSystemd::default()),
        Box::new(crate::system::fake::FakeKernel::default()),
        Box::new(crate::system::fake::FakeScripts::default()),
    )
    .with_sensors(Box::new(sensors));
    let requester = Requester::person("viewer", Role::Viewer, FrontEnd::Cli);
    let operation = find("hardware").expect("the operation");
    operation
        .call(&requester, &serde_json::json!({}), &host)
        .expect("lines")
        .sys_lines()
        .to_string()
}

use ReadingKind::{Fan, Temperature};

#[test]
fn the_processor_has_a_model_cores_counted_by_package_and_core_and_threads() {
    let text = "processor\t: 0\nmodel name\t:   Intel(R)  Core(TM) \t i7\nphysical id\t: 0\ncore id\t\t: 0\n\
                processor\t: 1\nmodel name\t: Intel(R) Core(TM) i7\nphysical id\t: 0\ncore id\t\t: 1\n\
                processor\t: 2\nphysical id\t: 0\ncore id\t\t: 0\n";
    let answer = lines(FakeSensors {
        cpu_info: Some(text.to_string()),
        ..FakeSensors::default()
    });
    assert_eq!(
        answer,
        "cpu-model\tIntel(R) Core(TM) i7\ncpu-cores\t2\ncpu-threads\t3\n"
    );
}

#[test]
fn without_core_ids_the_cpu_cores_line_then_the_threads_count() {
    let with_line = "processor : 0\nprocessor : 1\ncpu cores : 4\n";
    let without = "processor : 0\nprocessor : 1\ncpu cores : many\n";
    let answer = |text: &str| {
        lines(FakeSensors {
            cpu_info: Some(text.to_string()),
            ..FakeSensors::default()
        })
    };
    assert_eq!(answer(with_line), "cpu-cores\t4\ncpu-threads\t2\n");
    assert_eq!(answer(without), "cpu-cores\t2\ncpu-threads\t2\n");
    assert_eq!(answer(""), "");
}

#[test]
fn temperatures_get_nice_names_and_broken_sensors_and_disk_chips_are_left_out() {
    let answer = lines(FakeSensors {
        chips: vec![
            chip(
                "coretemp",
                &[
                    (Temperature, "temp1", "45000", "Package id 0"),
                    (Temperature, "temp2", "41999", "Core 0"),
                    (Temperature, "temp3", "0", "Core 1"),
                    (Temperature, "temp4", "150000", "Core 2"),
                    (Temperature, "temp5", "-5000", "Core 3"),
                    (Temperature, "temp6", "12x", "Core 4"),
                    (Temperature, "temp7", "", "Core 5"),
                ],
            ),
            chip("k10temp", &[(Temperature, "temp1", "60000", "Tctl")]),
            chip(
                "nct6798",
                &[
                    (Temperature, "temp1", "30000", ""),
                    (Temperature, "temp2", "31000", "SYSTIN"),
                ],
            ),
            chip("nvme", &[(Temperature, "temp1", "40000", "Composite")]),
            chip("iwlwifi_1", &[(Temperature, "temp1", "40000", "")]),
            chip("", &[(Temperature, "temp1", "40000", "")]),
        ],
        ..FakeSensors::default()
    });
    assert_eq!(
        answer,
        "temp\tCPU package\t45\ntemp\tCPU core 0\t41\ntemp\tCPU\t60\ntemp\tnct6798 temp1\t30\ntemp\tSYSTIN\t31\n"
    );
}

#[test]
fn a_fan_is_a_whole_number_named_by_its_label_or_the_chip_and_file() {
    let answer = lines(FakeSensors {
        chips: vec![chip(
            "it8688",
            &[
                (Fan, "fan1", "1200", "CPU_FAN"),
                (Fan, "fan2", "0", ""),
                (Fan, "fan3", "-1", ""),
                (Fan, "fan4", "12 3", ""),
            ],
        )],
        ..FakeSensors::default()
    });
    assert_eq!(answer, "fan\tCPU_FAN\t1200\nfan\tit8688 fan2\t0\n");
}
