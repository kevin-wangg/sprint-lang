mod pch;
mod submission;

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;
use std::{env, fs};

const USAGE: &str = "Sprint compiler

Usage:
  sprint check <file.sp>                       Type-check without generating C++
  sprint emit  <file.sp> [-o out.cpp]          Export C++20 (default stdout)
  sprint build <file.sp> [-o exe] [--release]  Compile an executable
  sprint run   <file.sp> [--release]           Compile and run a temporary executable
  sprint test  <file.sp> [--seed N]            Run deterministic stress tests

Options:
  --stats    Print timing and size statistics to stderr
  --release  Optimize generated C++ with -O3 (default -O0)
  --pch      Cache precompiled standard headers for build/run/test
  --asan     Enable AddressSanitizer for build/run/test
  --submission  Strip local stress and debug code for emit/build/run
  -h, --help Show this help

Set CXX to a C++20 compiler executable to override clang++ or g++.";

#[derive(PartialEq)]
enum Action {
    Check,
    Emit,
    Build,
    Run,
    Test,
}

struct Options {
    action: Action,
    input: PathBuf,
    output: Option<PathBuf>,
    release: bool,
    stats: bool,
    pch: bool,
    asan: bool,
    submission: bool,
    seed: Option<u64>,
}

fn parse_args() -> Result<Option<Options>, String> {
    let mut args = env::args_os().skip(1);
    let cmd = args.next().ok_or("missing command")?;
    let action = match cmd.to_str() {
        Some("-h" | "--help" | "help") => return Ok(None),
        Some("check") => Action::Check,
        Some("emit") => Action::Emit,
        Some("build") => Action::Build,
        Some("run") => Action::Run,
        Some("test") => Action::Test,
        _ => return Err(format!("unknown command '{}'", cmd.to_string_lossy())),
    };
    let mut input = None;
    let mut output = None;
    let mut release = false;
    let mut stats = false;
    let mut pch = false;
    let mut asan = false;
    let mut submission = false;
    let mut seed = None;
    let compiles = matches!(action, Action::Build | Action::Run | Action::Test);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("-h" | "--help") => return Ok(None),
            Some("--stats") => stats = true,
            Some("--release") if compiles => release = true,
            Some("--asan") if compiles => asan = true,
            Some("--pch") if compiles => pch = true,
            Some("--submission") if !matches!(action, Action::Check | Action::Test) => {
                submission = true
            }
            Some("--seed") if action == Action::Test => {
                if seed.is_some() {
                    return Err("duplicate --seed".into());
                }
                seed = Some(
                    args.next()
                        .and_then(|s| s.to_str()?.parse::<u64>().ok())
                        .ok_or("--seed expects an unsigned 64-bit integer")?,
                );
            }
            Some("-o") if matches!(action, Action::Build | Action::Emit) => {
                if output.is_some() {
                    return Err("duplicate -o".into());
                }
                let path = args.next().ok_or("expected path after -o")?;
                if path.is_empty() || path.to_string_lossy().starts_with('-') {
                    return Err("expected path after -o".into());
                }
                output = Some(PathBuf::from(path));
            }
            Some(s) if s.starts_with('-') => return Err(format!("unexpected option '{s}'")),
            _ if input.is_none() => input = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument '{}'", arg.to_string_lossy())),
        }
    }
    let input = input.ok_or("missing input .sp file")?;
    if action == Action::Build && output.is_none() {
        let mut name = input.file_stem().ok_or("missing file name")?.to_owned();
        name.push(env::consts::EXE_SUFFIX);
        output = Some(name.into());
    }
    Ok(Some(Options {
        action,
        input,
        output,
        release,
        stats,
        pch,
        asan,
        submission,
        seed,
    }))
}

// A private directory keeps concurrent builds separate and is removed on all error paths.
struct Scratch(PathBuf);

impl Scratch {
    fn new(parent: &Path) -> io::Result<Self> {
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        for n in 0..100 {
            let path = parent.join(format!(".sprint-{}-{n}", std::process::id()));
            match builder.create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

// Resolve once rather than spawning the compiler to query its version on every edit.
fn compiler() -> PathBuf {
    let find = |name: &str| {
        let exe = format!("{name}{}", env::consts::EXE_SUFFIX);
        env::split_paths(&env::var_os("PATH")?)
            .map(|dir| dir.join(&exe))
            .find(|p| p.is_file())
    };
    if let Some(cxx) = env::var_os("CXX") {
        let path = PathBuf::from(cxx);
        if path.components().count() == 1
            && let Some(name) = path.to_str()
        {
            return find(name).unwrap_or(path);
        }
        return path;
    }
    find("clang++")
        .or_else(|| find("g++"))
        .unwrap_or_else(|| "g++".into())
}

fn execute(opts: Options) -> Result<ExitCode, String> {
    let filename = opts.input.display();
    let src =
        fs::read_to_string(&opts.input).map_err(|e| format!("failed to read '{filename}': {e}"))?;
    let start = Instant::now();
    let mut typed =
        sprint::check(&src).map_err(|e| e.format_with_source(&filename.to_string(), &src))?;
    if opts.action == Action::Check {
        if opts.stats {
            eprintln!("frontend: {:.2} ms", start.elapsed().as_secs_f64() * 1000.0);
        }
        return Ok(ExitCode::SUCCESS);
    }
    if opts.action == Action::Test
        && !typed
            .main_stmts
            .iter()
            .any(|s| matches!(s, sprint::sema::TypedStmt::StressBlock { .. }))
    {
        return Err(format!("no stress tests found in '{filename}'"));
    }
    if opts.submission {
        submission::strip(&mut typed);
    }
    let mut cpp = sprint::codegen::emit_cpp(&typed);
    if opts.submission && opts.action == Action::Emit {
        cpp.insert_str(0, "#define SP_SUBMISSION 1\n");
    }
    let fe_ms = start.elapsed().as_secs_f64() * 1000.0;
    if opts.stats {
        eprintln!(
            "frontend: {fe_ms:.2} ms | emitted C++: {} bytes ({:.2} KB)",
            cpp.len(),
            cpp.len() as f64 / 1024.0
        );
    }
    if opts.action == Action::Emit && opts.output.is_none() {
        io::stdout()
            .write_all(cpp.as_bytes())
            .map_err(|e| format!("failed to write C++: {e}"))?;
        return Ok(ExitCode::SUCCESS);
    }

    // Stage next to the requested output so a failed build leaves the old file intact.
    let mut parent = env::temp_dir();
    if let Some(out) = &opts.output {
        if let Ok(target) = out.canonicalize() {
            if opts.input.canonicalize().as_ref().ok() == Some(&target) {
                return Err(format!("refusing to overwrite input '{filename}'"));
            }
            if !target.is_file() {
                return Err(format!("output '{}' is not a regular file", out.display()));
            }
        }
        parent = out.parent().ok_or("invalid output path")?.to_owned();
    }
    let scratch = Scratch::new(&parent).map_err(|e| {
        format!(
            "failed to create temporary directory in '{}': {e}",
            parent.display()
        )
    })?;
    let source = scratch.0.join("program.cpp");
    let artifact = if opts.action == Action::Emit {
        fs::write(&source, &cpp).map_err(|e| format!("failed to write temporary C++: {e}"))?;
        source
    } else {
        let mut defines = String::new();
        if opts.submission {
            defines.push_str("#define SP_SUBMISSION 1\n");
        }
        if opts.action == Action::Test {
            defines.push_str("#define SP_STRESS 1\n");
            if let Some(seed) = opts.seed {
                defines.push_str(&format!("#define SP_SEED {seed}ULL\n"));
            }
        }
        if defines.is_empty() {
            fs::write(&source, &cpp).map_err(|e| format!("failed to write temporary C++: {e}"))?;
        } else {
            let split = cpp
                .split_inclusive('\n')
                .take_while(|s| s.starts_with("#include <"))
                .map(str::len)
                .sum::<usize>();
            let mut body = String::with_capacity(cpp.len() + defines.len());
            body.push_str(&cpp[..split]);
            body.push_str(&defines);
            body.push_str(&cpp[split..]);
            fs::write(&source, &body).map_err(|e| format!("failed to write temporary C++: {e}"))?;
        }
        let binary = scratch
            .0
            .join(format!("program{}", env::consts::EXE_SUFFIX));
        let cxx = compiler();
        let start = Instant::now();
        let mut flags = vec!["-std=c++20", if opts.release { "-O3" } else { "-O0" }];
        if opts.release {
            flags.push("-DNDEBUG");
        }
        if opts.asan {
            flags.extend(["-fsanitize=address", "-fno-omit-frame-pointer", "-g"]);
        }
        let header = if opts.pch {
            pch::prepare(&cxx, &flags, &cpp, opts.stats)
                .map_err(|e| eprintln!("warning: skipping precompiled header: {e}"))
                .ok()
        } else {
            None
        };
        let compile = |header: Option<&Path>| {
            let mut cc = Command::new(&cxx);
            cc.args(&flags);
            if let Some(h) = header {
                cc.arg("-include").arg(h);
            }
            cc.arg(&source)
                .arg("-o")
                .arg(&binary)
                .status()
                .map_err(|e| format!("failed to invoke '{}': {e}", cxx.display()))
        };
        let mut status = compile(header.as_deref())?;
        if !status.success()
            && let Some(h) = header
        {
            eprintln!("warning: retrying without precompiled header");
            let _ = fs::remove_file(h.with_extension("hpp.gch"));
            status = compile(None)?;
        }
        if !status.success() {
            return Err("C++ compilation failed".into());
        }
        if opts.stats {
            eprintln!(
                "{}: {:.2} ms",
                cxx.display(),
                start.elapsed().as_secs_f64() * 1000.0
            );
        }
        binary
    };
    if let Some(out) = opts.output {
        fs::rename(artifact, &out)
            .map_err(|e| format!("failed to write '{}': {e}", out.display()))?;
        Ok(ExitCode::SUCCESS)
    } else {
        let status = Command::new(artifact)
            .status()
            .map_err(|e| format!("failed to run binary: {e}"))?;
        Ok(ExitCode::from(status.code().unwrap_or(1) as u8))
    }
}

fn main() -> ExitCode {
    match parse_args() {
        Ok(None) => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}\n\n{USAGE}");
            ExitCode::from(2)
        }
        Ok(Some(opts)) => execute(opts).unwrap_or_else(|e| {
            if e.starts_with("error: ") {
                eprintln!("{e}");
            } else {
                eprintln!("error: {e}");
            }
            ExitCode::FAILURE
        }),
    }
}
