use super::*;
use crate::Index;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn child() {
    let Some(dir) = std::env::var_os("SEGMENT_TEST_CRASH_DIR") else {
        return;
    };
    let dir = Path::new(&dir);
    let at = std::env::var("SEGMENT_TEST_CRASH_PHASE").unwrap();
    publish(&dir.join("live"), 2, [Ok((3, 202))], |phase| {
        if phase == at {
            fs::write(dir.join("ready"), []).unwrap();
            loop {
                std::thread::park();
            }
        }
    })
    .unwrap();
}
#[test]
fn kill_at_publication_boundaries() {
    let temp = std::env::temp_dir().join("segment-crash-test");
    let scratch = Scratch::create(&temp).unwrap();
    let live = scratch.0.join("live");
    for phase in ["written", "synced", "renamed"] {
        build_sorted(&live, 1, [Ok((3, 101))]).unwrap();
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "build::crash::child", "--nocapture"])
            .env("SEGMENT_TEST_CRASH_DIR", &scratch.0)
            .env("SEGMENT_TEST_CRASH_PHASE", phase)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let marker = scratch.0.join("ready");
        while !marker.exists() {
            if Instant::now() >= deadline || child.try_wait().unwrap().is_some() {
                let _ = child.kill();
                let _ = child.wait();
                panic!("child missed checkpoint {phase}");
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        child.kill().unwrap();
        child.wait().unwrap();
        fs::remove_file(marker).unwrap();
        let expected = if phase == "renamed" { 202 } else { 101 };
        assert_eq!(Index::open(&live).unwrap().get(3).unwrap(), Some(expected));
    }
}
