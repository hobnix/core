use super::*;
use std::fs;

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("hobnix-sensors-{}-{name}", std::process::id()));
    fs::remove_dir_all(&path).unwrap_or_default();
    fs::create_dir_all(&path).expect("folder");
    path
}

fn files(config_cpu: &Path, config_hwmon: &Path) -> SensorFiles {
    SensorFiles::new(&Config::from_variables([
        ("HS_CPUINFO", config_cpu.as_os_str()),
        ("HS_HWMON_DIR", config_hwmon.as_os_str()),
    ]))
}

#[test]
fn chips_come_in_name_order_with_temperatures_before_fans_and_unreadable_things_left_out() {
    let root = folder("order");
    let second = root.join("hwmon10");
    let first = root.join("hwmon2");
    fs::create_dir_all(&first).expect("first");
    fs::create_dir_all(&second).expect("second");
    fs::write(root.join("hwmonfile"), "not a folder").expect("file");
    fs::write(first.join("name"), "coretemp\n").expect("name");
    fs::write(first.join("fan1_input"), "1200\n").expect("fan");
    fs::write(first.join("temp2_input"), "50000\n").expect("temp2");
    fs::write(first.join("temp1_input"), "45000\n\n").expect("temp1");
    fs::write(first.join("temp1_label"), "Package id 0\n").expect("label");
    fs::write(first.join("temp10_input"), "52000\n").expect("temp10");
    fs::write(first.join("temp_input"), "1\n").expect("no digit");
    fs::write(first.join("temp3_x"), "1\n").expect("other");
    fs::create_dir_all(first.join("temp9_input")).expect("a folder cannot be read as a file");
    let chips = files(&root.join("none"), &root).chips().expect("chips");
    let names: Vec<_> = chips.iter().map(|chip| chip.name.as_str()).collect();
    assert_eq!(
        names,
        ["", "coretemp"],
        "hwmon10 sorts before hwmon2 as bytes"
    );
    let ids: Vec<_> = chips
        .iter()
        .flat_map(|chip| chip.readings.iter().map(|reading| reading.id.as_str()))
        .collect();
    assert_eq!(ids, ["temp10", "temp1", "temp2", "fan1"]);
    let reading = chips
        .iter()
        .flat_map(|chip| &chip.readings)
        .find(|reading| reading.id == "temp1")
        .expect("temp1");
    assert_eq!(
        (reading.value.as_str(), reading.label.as_str()),
        ("45000", "Package id 0")
    );
    fs::remove_dir_all(&root).expect("clean up");
}

#[test]
fn a_missing_folder_or_cpu_file_is_nothing_not_an_error() {
    let nothing = std::env::temp_dir().join("hobnix-sensors-does-not-exist");
    let sensors = files(&nothing, &nothing);
    assert_eq!(sensors.cpu_info().expect("answer"), None);
    assert!(sensors.chips().expect("answer").is_empty());
}

#[test]
fn the_cpu_text_is_read_as_it_is() {
    let root = folder("cpu");
    fs::write(root.join("cpuinfo"), "processor\t: 0\nmodel name\t: X\n").expect("file");
    let sensors = files(&root.join("cpuinfo"), &root);
    assert_eq!(
        sensors.cpu_info().expect("answer").as_deref(),
        Some("processor\t: 0\nmodel name\t: X\n")
    );
    fs::remove_dir_all(&root).expect("clean up");
}
