use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Project(PathBuf);

impl Project {
    fn new(name: &str, src: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sprint test {} {name}", std::process::id()));
        fs::create_dir(&path).unwrap();
        let project = Self(path);
        fs::write(project.0.join("main.sp"), src).unwrap();
        project
    }

    fn sprint(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_sprint"));
        cmd.current_dir(&self.0).args(args).env("TMPDIR", &self.0);
        cmd
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn counted_read_finishes_with_stdin_still_open() {
    use std::io::Write;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let project = Project::new("stream", "a = read<int>(10);\nprintln(a[0], a.last());");
    let exe = format!("solution{}", std::env::consts::EXE_SUFFIX);
    let build = project
        .sprint(&["build", "main.sp", "-o", &exe])
        .output()
        .unwrap();
    assert!(build.status.success(), "{build:?}");

    let mut child = Command::new(project.0.join(exe))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Keep the writer alive so a reader that waits for EOF will time out.
    let mut input = child.stdin.take().unwrap();
    input.write_all(b"1 2 3 4 5\n6 7 8 9 10\n").unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while child.try_wait().unwrap().is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            child.wait().unwrap();
            panic!("read<int>(10) blocked after ten complete tokens");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(input);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"1 10\n");
}

#[test]
fn check_and_emit_do_not_need_a_cpp_compiler() {
    let project = Project::new("check", "println(42);");
    for cmd in ["check", "emit"] {
        let out = project
            .sprint(&[cmd, "main.sp", "--stats"])
            .env("CXX", "missing-compiler")
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("frontend:"));
        if cmd == "check" {
            assert!(out.stdout.is_empty());
        } else {
            assert_eq!(
                out.stdout,
                sprint::compile_to_cpp("println(42);").unwrap().as_bytes()
            );
        }
    }
}

#[test]
fn check_reports_source_location_in_characters() {
    let project = Project::new("diagnostics", "x = 2;\r\n\tprint(\"é\", missing);\r\n");
    let out = project.sprint(&["check", "main.sp"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let err = String::from_utf8(out.stderr).unwrap();
    assert!(err.contains("main.sp:2:13"), "{err}");
    assert!(err.contains("\n   | \t           ^^^^^^^"), "{err}");
    assert!(!err.contains('\r'));
}

#[test]
fn invalid_arguments_and_failed_builds_preserve_files() {
    let project = Project::new("output", "println(5);");
    fs::write(project.0.join("previous"), "original").unwrap();
    for args in [
        &["run", "main.sp", "-o", "previous"][..],
        &["build", "main.sp", "-o", "--stats"],
        &["emit", "main.sp", "-o", "previous", "-o", "other"],
    ] {
        assert_eq!(
            project.sprint(args).output().unwrap().status.code(),
            Some(2)
        );
    }
    for path in ["./main.sp", "previous"] {
        let out = project
            .sprint(&["build", "main.sp", "-o", path])
            .env("CXX", "missing-compiler")
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1));
        let msg = if path == "previous" {
            "missing-compiler"
        } else {
            "overwrite input"
        };
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(msg),
            "{out:?}"
        );
    }
    assert!(
        !project
            .sprint(&["emit", "main.sp", "-o", "./main.sp"])
            .output()
            .unwrap()
            .status
            .success()
    );
    assert_eq!(
        fs::read_to_string(project.0.join("main.sp")).unwrap(),
        "println(5);"
    );
    assert_eq!(
        fs::read_to_string(project.0.join("previous")).unwrap(),
        "original"
    );
    assert_eq!(fs::read_dir(&project.0).unwrap().count(), 2);
}

#[test]
fn help_and_run() {
    let project = Project::new("run", "println(3 + 4);");
    let help = project.sprint(&["--help"]).output().unwrap();
    assert!(help.status.success());
    assert!(String::from_utf8_lossy(&help.stdout).contains("sprint check"));
    let out = project
        .sprint(&["run", "main.sp", "--release"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"7\n");
    assert!(!fs::read_dir(&project.0).unwrap().any(|e| {
        e.unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with(".sprint-")
    }));
}

#[test]
fn repeated_build_reuses_headers_and_picks_up_edits() {
    let project = Project::new("pch", "println(11);");
    let exe = format!("result{}", std::env::consts::EXE_SUFFIX);
    for (value, expected) in [(11, "pch: building"), (12, "pch: hit")] {
        fs::write(project.0.join("main.sp"), format!("println({value});")).unwrap();
        let out = project
            .sprint(&["build", "main.sp", "--pch", "--stats", "-o", &exe])
            .env("SPRINT_CACHE_DIR", project.0.join("cache"))
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(expected),
            "{out:?}"
        );
        let run = Command::new(project.0.join(&exe)).output().unwrap();
        assert_eq!(run.stdout, format!("{value}\n").as_bytes());
    }
    let out = project
        .sprint(&["emit", "--submission", "main.sp", "-o", "solution.cpp"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(
        fs::read_to_string(project.0.join("solution.cpp"))
            .unwrap()
            .starts_with("#define SP_SUBMISSION 1\n")
    );
}

#[test]
fn stress_cli_rejects_invalid_seeds_and_submission_mode() {
    let project = Project::new("seed", "println(7);");
    for args in [
        &["test", "main.sp", "--seed", "18446744073709551616"][..],
        &["test", "main.sp", "--seed", "-1"],
        &["test", "main.sp", "--seed", "1", "--seed", "2"],
        &["test", "main.sp", "--submission"],
        &["run", "main.sp", "--seed", "123"],
    ] {
        assert_eq!(
            project.sprint(args).output().unwrap().status.code(),
            Some(2)
        );
    }
}

#[test]
fn submission_removes_local_only_code() {
    let project = Project::new(
        "submission",
        r#"
        fn answer(n: int) -> int {
            if n > 0 { debug(n); }
            return n;
        }
        stress 5 {
            x = random(0..10);
            assert answer(x) == x;
        }
        println(answer(42));
    "#,
    );
    let out = project
        .sprint(&["emit", "main.sp", "--submission"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let cpp = String::from_utf8(out.stdout).unwrap();
    for helper in ["sp_run_stress", "sp_dbg_val", "sp_gen", "<sstream>"] {
        assert!(!cpp.contains(helper), "unexpected {helper} in submission");
    }
    let out = project
        .sprint(&["run", "main.sp", "--submission"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"42\n");
    assert!(out.stderr.is_empty(), "{out:?}");
}

#[test]
fn stress_seed_reproduces_a_failure() {
    let project = Project::new(
        "stress",
        r#"
        stress 20 {
            x = random(1..100);
            assert x == 0;
        }
    "#,
    );
    let args = ["test", "main.sp", "--seed", "731"];
    let first = project.sprint(&args).output().unwrap();
    let second = project.sprint(&args).output().unwrap();
    assert!(!first.status.success(), "{first:?}");
    assert_eq!(first.stderr, second.stderr);
    let report = String::from_utf8(first.stderr).unwrap();
    assert!(
        report.contains("seed=731") && report.contains("lhs = 1"),
        "{report}"
    );
}
