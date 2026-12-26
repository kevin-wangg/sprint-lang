//! Cache only the standard headers used by this program. The emitted C++ remains standalone.
use crate::Scratch;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{env, fs, io};

fn cache_dir() -> io::Result<PathBuf> {
    env::var_os("SPRINT_CACHE_DIR")
        .map(PathBuf::from)
        .or_else(|| env::var_os("XDG_CACHE_HOME").map(|p| PathBuf::from(p).join("sprint")))
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".cache/sprint")))
        .ok_or_else(|| io::Error::other("set SPRINT_CACHE_DIR to a writable cache directory"))
}

pub fn prepare(cxx: &Path, flags: &[&str], cpp: &str, stats: bool) -> io::Result<PathBuf> {
    let includes = cpp
        .split_inclusive('\n')
        .take_while(|s| s.starts_with("#include <"))
        .collect::<String>();
    if includes.is_empty() {
        return Err(io::Error::other("no leading standard headers"));
    }
    let compiler = cxx.metadata()?;
    let mut key = DefaultHasher::new();
    (
        cxx,
        cxx.canonicalize()?,
        compiler.len(),
        compiler.modified()?,
        flags,
        &includes,
    )
        .hash(&mut key);
    for name in [
        "CPATH",
        "CPLUS_INCLUDE_PATH",
        "SDKROOT",
        "DEVELOPER_DIR",
        "MACOSX_DEPLOYMENT_TARGET",
    ] {
        env::var_os(name).hash(&mut key);
    }
    let dir = cache_dir()?.join(format!("{:016x}", key.finish()));
    fs::create_dir_all(&dir)?;
    let header = dir.join("sprint.hpp");
    let pch = dir.join("sprint.hpp.gch");
    if pch.is_file() && fs::read_to_string(&header).is_ok_and(|s| s == includes) {
        if stats {
            eprintln!("pch: hit");
        }
        return Ok(header);
    }
    if stats {
        eprintln!("pch: building");
    }
    let scratch = Scratch::new(&dir)?;
    // Clang remembers the header's absolute path. Keep it stable, and only publish
    // the compiled file once complete, even when two builds race on the same key.
    let tmp = scratch.0.join("header");
    // Only write `sprint.hpp` if missing or content changed so concurrent builds
    // don't bump its mtime and invalidate another build's freshly compiled `.gch`.
    if fs::read_to_string(&header).ok().as_deref() != Some(includes.as_str()) {
        fs::write(&tmp, &includes)?;
        fs::rename(&tmp, &header)?;
    }
    let status = Command::new(cxx)
        .args(flags)
        .args(["-x", "c++-header"])
        .arg(&header)
        .arg("-o")
        .arg(&tmp)
        .status()?;
    if !status.success() {
        return Err(io::Error::other("precompilation failed"));
    }
    fs::rename(tmp, pch)?;
    Ok(header)
}
