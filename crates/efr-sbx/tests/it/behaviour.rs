//! The behaviour tests of the spec's section 16.2 that need only the launcher and a call
//! dir: status, signals, the private tmp, the state between calls, overlays, grants,
//! the exit child and setup failures.

use std::fs;
use std::io::{BufRead as _, BufReader, Read};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use efr_protocol::{CacheMode, DesktopKind, Grant};
use efr_sandbox::{CacheOverlay, DesktopSocket, SpecLaunch, WriteRoot, WriteRootKind};

use crate::support::{Fixture, Run, need, q, run_with_timeout, sandbox_or_skip, write};

#[test]
fn exit_status_propagates() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run("exit 7");
    run.expect_status(7);
    assert_eq!(run.result().exit_code, Some(7));
    assert_eq!(run.result().setup_error, None);
}

#[test]
fn signal_status_propagates() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run("kill -TERM $$");
    run.expect_status(143);
    assert_eq!(run.result().signal, Some(15));
}

#[test]
fn setup_failure_is_not_command_failure() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let run = fixture.run("exit 125");
    run.expect_status(125);
    assert_eq!(run.result().setup_error, None);
    assert_eq!(run.result().exit_code, Some(125));
    // A write root inside a mask refuses the plan: nothing runs.
    let marker = fixture.project.join("ran");
    let project = fixture.project.clone();
    fixture.mask(&project, efr_sandbox::MaskKind::User);
    let run = fixture.run(&format!("touch {}", q(&marker)));
    run.expect_status(125);
    assert!(run.result().setup_error.as_deref().unwrap_or_default().contains("cannot run here"));
    assert!(!marker.exists());
}

/// An executable script at `path`.
fn script(path: &Path, text: &str) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn bwrap_setup_error_not_in_output() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    // The real bwrap with an option it does not know: it fails before the command.
    let bwrap = fixture.base.join("bwrap");
    let real = fixture.spec.runtime.bwrap.display().to_string();
    script(
        &bwrap,
        &format!("#!/bin/sh\nexec {} --efr-no-such-option \"$@\"\n", q(Path::new(&real))),
    );
    fixture.spec.runtime.bwrap = bwrap;
    let run = fixture.run("print ran");
    run.expect_status(125);
    let error = run.result().setup_error.clone().unwrap_or_default();
    assert!(error.contains("efr-no-such-option"), "{run:#?}");
    assert!(!run.stderr.contains("bwrap"), "{run:#?}");
    assert!(!run.stdout.contains("ran"), "{run:#?}");
}

#[test]
fn two_caches_on_one_layer_dir_refuse_the_call() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let first = fixture.home.join(".cache");
    let second = fixture.home.join(".npm");
    fs::create_dir_all(&first).unwrap();
    fs::create_dir_all(&second).unwrap();
    let shared = CacheOverlay::new(&first, &fixture.spec.runtime.sandbox_dir, &fixture.home);
    fixture.spec.caches.push(shared.clone());
    fixture.spec.caches.push(CacheOverlay { target: second, ..shared });
    let marker = fixture.project.join("ran");
    let run = fixture.run(&format!("touch {}", q(&marker)));
    run.expect_status(125);
    let error = run.result().setup_error.clone().unwrap_or_default();
    assert!(error.contains("cannot run here") && error.contains("layer dir"), "{run:#?}");
    assert!(!marker.exists());
}

#[test]
fn overlay_back_to_back_calls_mount_every_time() {
    // With the kernel's index=on, the upper dir stayed busy for a few milliseconds after
    // a call, and the next call's mount failed with EBUSY. The helper mounts with
    // index=off, and the launcher tears the last call's mounts down before it ends.
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    write(&cache.join("index"), "one\n");
    fixture.cache(&cache);
    for n in 0..30 {
        let run = fixture.run(&format!("print {n} >> {}/calls", q(&cache)));
        run.expect_status(0);
        assert_eq!(run.result().setup_error, None, "{run:#?}");
    }
    let run = fixture.run(&format!("wc -l < {}/calls", q(&cache)));
    assert_eq!(run.stdout.trim(), "30", "{run:#?}");
    assert!(!cache.join("calls").exists(), "the writes reached the user's cache");
}

#[test]
fn a_call_waits_while_another_launch_holds_the_layers_of_its_conversation() {
    // The overlays have no index, so the kernel would let two of them share an upper
    // dir; the launcher holds a lock on the conversation's layer dir instead.
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    write(&cache.join("index"), "one\n");
    fixture.cache(&cache);
    let layers = fixture.spec.runtime.sandbox_dir.join("cache");
    fs::create_dir_all(fixture.spec.caches[0].upper.parent().unwrap()).unwrap();
    let held = fs::File::open(&layers).unwrap();
    rustix::fs::flock(&held, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let marker = fixture.project.join("ran");
    let call_dir = fixture.prepare(&format!("cat {}/index > {}", q(&cache), q(&marker)));
    let child = fixture.command(&call_dir, &fixture.project).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    assert!(!marker.exists(), "the call ran while another launch held its layers");
    assert!(!call_dir.join("started").exists(), "bwrap started while the layers were held");
    drop(held);
    let output = child.wait_with_output().unwrap();
    let run = fixture
        .collect(&call_dir, (output.status.code().unwrap_or(-1), String::new(), String::new()));
    run.expect_status(0);
    assert_eq!(fs::read_to_string(&marker).unwrap(), "one\n");
}

#[test]
fn a_cache_inside_another_cache_runs_in_either_order() {
    // The inner cache came first and got an overlay of its own, and the helper failed to
    // move it onto the outer overlay (EINVAL): every call failed at setup.
    let ready = sandbox_or_skip!();
    for mode in [CacheMode::Overlay, CacheMode::Tmp] {
        let mut fixture = Fixture::new(&ready);
        fixture.spec.cache_mode = mode;
        let outer = fixture.home.join(".cache");
        let inner = outer.join("pip");
        write(&inner.join("index"), "one\n");
        // ~/.cargo is a link into ~/.cache, and its pins still hold.
        let cargo = outer.join("cargo");
        write(&cargo.join("config.toml"), "[build]\n");
        let link = fixture.home.join(".cargo");
        std::os::unix::fs::symlink(&cargo, &link).unwrap();
        fixture.cache(&link);
        fixture.cache(&inner);
        fixture.cache(&outer);
        let run = fixture.run(&format!(
            "print two >> {0}/index && cat {0}/index; print x >> {1}/config.toml; print $?",
            q(&inner),
            q(&link),
        ));
        run.expect_status(0);
        assert_eq!(run.result().setup_error, None, "{mode:?}: {run:#?}");
        assert!(run.stdout.starts_with("one\ntwo\n"), "{mode:?}: {run:#?}");
        assert!(run.stdout.ends_with("1\n"), "{mode:?}: the pin did not hold: {run:#?}");
        assert_eq!(fs::read_to_string(inner.join("index")).unwrap(), "one\n");
        assert_eq!(fs::read_to_string(cargo.join("config.toml")).unwrap(), "[build]\n");
    }
}

#[test]
fn tmp_cache_writes_go_away_after_the_call() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.spec.cache_mode = CacheMode::Tmp;
    let cache = fixture.home.join(".cache");
    write(&cache.join("index"), "one\n");
    fixture.cache(&cache);
    let run = fixture.run(&format!(
        "print two > {0}/index && print new > {0}/new && cat {0}/index {0}/new",
        q(&cache)
    ));
    run.expect_status(0);
    assert_eq!(run.stdout, "two\nnew\n", "{run:#?}");
    assert_eq!(fs::read_to_string(cache.join("index")).unwrap(), "one\n");
    assert!(!cache.join("new").exists());
    let run = fixture.run(&format!("cat {0}/index; ls {0}", q(&cache)));
    assert_eq!(run.stdout, "one\nindex\n", "{run:#?}");
}

/// A fixture in the `tmp` mode with `~/.cargo` kept (`sandbox.keep_downloads`) and
/// `~/.cache` not kept; returns the two caches.
fn tmp_with_kept_cargo(fixture: &mut Fixture) -> (std::path::PathBuf, std::path::PathBuf) {
    fixture.spec.cache_mode = CacheMode::Tmp;
    let cargo = fixture.home.join(".cargo");
    let cache = fixture.home.join(".cache");
    write(&cargo.join("registry/index"), "lower\n");
    write(&cargo.join("config.toml"), "[build]\n");
    write(&cache.join("index"), "lower\n");
    fixture.cache(&cargo);
    fixture.cache(&cache);
    keep_cargo(fixture);
    (cargo, cache)
}

/// Sets `keep` on the fixture's `~/.cargo` cache again, after a change of the
/// conversation made its overlays anew.
fn keep_cargo(fixture: &mut Fixture) {
    let cargo = fixture.home.join(".cargo");
    for cache in &mut fixture.spec.caches {
        cache.keep = cache.target == cargo;
    }
}

#[test]
fn keep_cache_survives_calls() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let (cargo, cache) = tmp_with_kept_cargo(&mut fixture);
    let run = fixture.run(&format!(
        "print kept > {0}/registry/x && print gone > {1}/x && cat {0}/registry/x {1}/x",
        q(&cargo),
        q(&cache)
    ));
    run.expect_status(0);
    assert_eq!(run.result().setup_error, None, "{run:#?}");
    assert_eq!(run.stdout, "kept\ngone\n", "{run:#?}");
    // The next call of the conversation finds the download, and the other cache is
    // fresh again.
    let run = fixture.run(&format!(
        "cat {0}/registry/x {0}/registry/index; ls {1}",
        q(&cargo),
        q(&cache)
    ));
    run.expect_status(0);
    assert_eq!(run.stdout, "kept\nlower\nindex\n", "{run:#?}");
    // Nothing reached the user's caches; the download lies in the private layer.
    assert!(!cargo.join("registry/x").exists(), "the write reached the user's ~/.cargo");
    assert!(!cache.join("x").exists(), "the write reached the user's ~/.cache");
    let kept = fixture.spec.caches.iter().find(|overlay| overlay.target == cargo).unwrap();
    assert_eq!(fs::read_to_string(kept.upper.join("registry/x")).unwrap(), "kept\n");
    // The pins of ~/.cargo hold in a kept cache too.
    let run = fixture.run(&format!("print x >> {}/config.toml; print $?", q(&cargo)));
    assert_eq!(run.stdout.trim(), "1", "the pin did not hold: {run:#?}");
}

#[test]
fn keep_cache_not_in_other_conversation() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let (cargo, _) = tmp_with_kept_cargo(&mut fixture);
    fixture.run(&format!("print kept > {}/registry/x", q(&cargo))).expect_status(0);
    let old = fixture.switch_conversation();
    keep_cargo(&mut fixture);
    let run = fixture.run(&format!("ls {}/registry", q(&cargo)));
    run.expect_status(0);
    assert_eq!(run.stdout, "index\n", "another conversation saw the download: {run:#?}");
    let new_layer = fixture.spec.caches.iter().find(|overlay| overlay.target == cargo).unwrap();
    let old_layer = old.caches.iter().find(|overlay| overlay.target == cargo).unwrap();
    assert_ne!(new_layer.upper, old_layer.upper);
    assert!(old_layer.upper.join("registry/x").exists());
}

#[test]
fn keep_cache_waits_for_the_layer_lock() {
    // The conversation's layer lock also covers a kept cache in the `tmp` mode, so two
    // overlays never share its upper dir. A launch that cannot get the lock in time
    // fails at setup, and its call does not run.
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let (cargo, _) = tmp_with_kept_cargo(&mut fixture);
    let kept = fixture.spec.caches.iter().find(|overlay| overlay.target == cargo).unwrap();
    let layers = kept.upper.parent().unwrap().parent().unwrap().to_path_buf();
    assert_eq!(layers, fixture.spec.runtime.sandbox_dir.join("cache"));
    fs::create_dir_all(kept.upper.parent().unwrap()).unwrap();
    let held = fs::File::open(&layers).unwrap();
    rustix::fs::flock(&held, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let marker = fixture.project.join("ran");
    let run = fixture.run(&format!("touch {}", q(&marker)));
    run.expect_status(125);
    let error = run.result().setup_error.clone().unwrap_or_default();
    assert!(error.contains("still used its cache layers"), "{run:#?}");
    assert!(!marker.exists(), "the call ran while another launch held its layers");
    drop(held);
    fixture.run(&format!("touch {}", q(&marker))).expect_status(0);
    assert!(marker.exists());
}

#[test]
fn cache_upper_lists_whiteouts() {
    let ready = sandbox_or_skip!();
    for mode in [CacheMode::Tmp, CacheMode::Overlay] {
        let mut fixture = Fixture::new(&ready);
        fixture.spec.cache_mode = mode;
        let cache = fixture.home.join(".cache");
        for file in ["gone", "dir/a", "dir/sub/b", "remade/c", "moved/d", "again"] {
            write(&cache.join(file), "lower\n");
        }
        fixture.cache(&cache);
        // A delete of a lower file and of a lower dir, a dir deleted and made again,
        // a moved dir, a file deleted and written again, and a new file deleted.
        let run = fixture.run(&format!(
            "cd {} && rm gone && rm -rf dir && rm -rf remade && mkdir remade && \
             mv moved elsewhere && rm again && print new > again && \
             print tmp > fresh && rm fresh && ls",
            q(&cache)
        ));
        run.expect_status(0);
        assert_eq!(run.stdout, "again\nelsewhere\nremade\n", "{mode:?}: {run:#?}");

        let summary = &run.result().summary;
        let mut listed = summary.cache_deletes.clone();
        listed.sort();
        assert_eq!(
            listed,
            [cache.join("dir"), cache.join("gone"), cache.join("moved")],
            "{mode:?}: {run:#?}"
        );
        assert_eq!(summary.cache_deletes_more, 1, "{mode:?}: the remade dir: {run:#?}");
        for file in ["gone", "dir/a", "dir/sub/b", "remade/c", "moved/d", "again"] {
            assert_eq!(fs::read_to_string(cache.join(file)).unwrap(), "lower\n", "{mode:?}");
        }
        let lap = run.result().timings.iter().any(|timing| timing.phase == "cache_deletes");
        assert!(lap, "{mode:?}: the walk has a timing lap: {run:#?}");
    }
}

#[test]
fn a_failed_layer_helper_stops_the_call() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    fs::create_dir_all(&cache).unwrap();
    fixture.cache(&cache);
    // A launcher whose layer helper fails, and which is the real one otherwise.
    let launcher = fixture.runtime.join("efr-sbx");
    let real = q(&fixture.ready.bin);
    script(
        &launcher,
        &format!(
            "#!/bin/sh\nif [ \"$1\" = layers ]; then echo 'planted helper failure' >&2; \
             exit 125; fi\nexec {real} \"$@\"\n"
        ),
    );
    fixture.spec.runtime.launcher = launcher;
    let marker = fixture.project.join("ran");
    let run = fixture.run(&format!("touch {}", q(&marker)));
    run.expect_status(125);
    let error = run.result().setup_error.clone().unwrap_or_default();
    assert!(error.contains("cache overlays did not mount"), "{run:#?}");
    assert!(error.contains("planted helper failure"), "{run:#?}");
    assert!(!marker.exists(), "the call ran without its overlays");
}

#[test]
fn stdin_reaches_a_sandboxed_read() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let answer = fixture.base.join("answer");
    fs::write(&answer, "yes\n").unwrap();
    let run = fixture.call("read -r reply; print got-$reply", &fixture.project, |command| {
        command.stdin(Stdio::from(fs::File::open(&answer).unwrap()));
    });
    run.expect_status(0);
    assert!(run.stdout.contains("got-yes"), "{run:#?}");
}

#[test]
fn stderr_reopen_works() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let flags = rustix::pty::OpenptFlags::RDWR | rustix::pty::OpenptFlags::NOCTTY;
    let master = rustix::pty::openpt(flags).unwrap();
    rustix::pty::grantpt(&master).unwrap();
    rustix::pty::unlockpt(&master).unwrap();
    let name = rustix::pty::ptsname(&master, Vec::new()).unwrap();
    let slave = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(i32::try_from(rustix::fs::OFlags::NOCTTY.bits()).unwrap())
        .open(name.to_string_lossy().as_ref())
        .unwrap();
    let run = fixture.call("print reopen-ok > /dev/stderr && exit 0", &fixture.project, |c| {
        c.stderr(Stdio::from(slave));
    });
    run.expect_status(0);
    rustix::io::ioctl_fionbio(&master, true).unwrap();
    let mut text = Vec::new();
    let _ = fs::File::from(master).read_to_end(&mut text);
    assert!(String::from_utf8_lossy(&text).contains("reopen-ok"));
}

#[test]
fn openpty_works_inside() {
    let ready = sandbox_or_skip!();
    need!("script");
    let fixture = Fixture::new(&ready);
    let run = fixture.run("script -qec 'echo pty-ok' /dev/null");
    run.expect_status(0);
    assert!(run.stdout.contains("pty-ok"), "{run:#?}");
}

#[test]
fn tmp_private_and_kept_in_conversation() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let name = format!("efr-sbx-private-{}", std::process::id());
    fixture.run(&format!("print kept > /tmp/{name}")).expect_status(0);
    assert!(!Path::new("/tmp").join(&name).exists(), "the host's /tmp got the file");
    assert!(fixture.private_tmp().join(&name).exists());
    let run = fixture.run(&format!("cat /tmp/{name}"));
    assert!(run.stdout.contains("kept"), "{run:#?}");
    fixture.switch_conversation();
    let run = fixture.run(&format!("cat /tmp/{name}"));
    assert!(!run.stdout.contains("kept"), "another conversation saw it: {run:#?}");
}

#[test]
fn cwd_under_host_tmp_starts_in_scratch() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let host_tmp = tempfile::Builder::new().prefix("efr-sbx").tempdir_in("/tmp").unwrap();
    let run = fixture.call("pwd", host_tmp.path(), |_| {});
    run.expect_status(0);
    let scratch = fixture.spec.runtime.scratch.display().to_string();
    assert_eq!(run.stdout.trim(), scratch, "{run:#?}");
    let hidden = run.result().hidden_cwd.clone();
    assert_eq!(hidden.as_deref(), Some(host_tmp.path()));
}

#[test]
fn ps_sees_host_processes() {
    let ready = sandbox_or_skip!();
    need!("ps");
    let fixture = Fixture::new(&ready);
    let run = fixture.run("ps -e -o pid=");
    run.expect_status(0);
    let me = std::process::id().to_string();
    assert!(run.stdout.lines().any(|line| line.trim() == me), "{run:#?}");
}

#[test]
fn git_commit_works_with_pins() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    fixture.git_init();
    let run = fixture.run(
        "print x > a && git add a && git commit -qm a && git switch -qc feat && \
         git stash list && git log --oneline | wc -l",
    );
    run.expect_status(0);
    assert_eq!(run.stdout.trim(), "2", "{run:#?}");
}

#[test]
fn overlay_upper_below_state_mask() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    write(&cache.join("go-build/old"), "old\n");
    fixture.cache(&cache);
    let run = fixture.run(&format!(
        "print new > {}/go-build/new && cat {}/go-build/old && ls -A {}",
        q(&cache),
        q(&cache),
        q(&fixture.state)
    ));
    run.expect_status(0);
    assert_eq!(run.stdout, "old\n", "{run:#?}");
    assert!(!cache.join("go-build/new").exists(), "the write reached the user's cache");
    let upper = &fixture.spec.caches[0].upper;
    assert!(upper.join("go-build/new").exists());
}

#[test]
fn overlay_lower_changes_between_calls() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    write(&cache.join("index"), "one\n");
    fixture.cache(&cache);
    fixture.run(&format!("cat {}/index", q(&cache))).expect_status(0);
    write(&cache.join("index"), "two\n");
    write(&cache.join("fetched-later"), "later\n");
    let run = fixture.run(&format!("cat {}/index {}/fetched-later", q(&cache), q(&cache)));
    run.expect_status(0);
    // A file the sandbox never copied up shows the user's newer content.
    assert_eq!(run.stdout, "two\nlater\n", "{run:#?}");
}

#[test]
fn overlay_lower_changes_during_call() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    write(&cache.join("index"), "one\n");
    fixture.cache(&cache);
    // The project is shared with the test. The call writes `read` after its first read
    // of the index, then waits for `changed`. The test changes the user's cache in that
    // gap, so a slow launch cannot move the change before the first read.
    let read = fixture.project.join("read");
    let changed = fixture.project.join("changed");
    let line = format!(
        "cat {c}/index; : > {read}; until [[ -e {changed} ]]; do sleep 0.01; done; \
         cat {c}/index; ls {c}",
        c = q(&cache),
        read = q(&read),
        changed = q(&changed),
    );
    let index = cache.join("index");
    let ended = AtomicBool::new(false);
    let (run, did_change) = std::thread::scope(|scope| {
        let changer = scope.spawn(|| {
            while !read.exists() {
                if ended.load(Ordering::SeqCst) {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            fs::write(&index, "two\n").unwrap();
            fs::write(index.with_file_name("new"), "new\n").unwrap();
            fs::write(&changed, "").unwrap();
            true
        });
        let run = fixture.run(&line);
        ended.store(true, Ordering::SeqCst);
        (run, changer.join().unwrap())
    });
    assert!(did_change, "the call never read the index: {run:#?}");
    // The kernel calls changes below a mounted overlay undefined; the call must still
    // end normally and see one of the two contents.
    run.expect_status(0);
    let lines: Vec<&str> = run.stdout.lines().collect();
    assert_eq!(lines.first(), Some(&"one"), "{run:#?}");
    assert!(matches!(lines.get(1), Some(&("one" | "two"))), "{run:#?}");
}

#[test]
fn exit_child_survivor_cannot_read_next_input() {
    let ready = sandbox_or_skip!();
    need!("setsid");
    let mut fixture = Fixture::new(&ready);
    fixture.spec.launch = SpecLaunch::Unsandboxed;
    // The line waits until both jobs run sleep: a call that ends first stops a forked
    // zsh, which the summary names `zsh`, not `sleep`. A setsid that forked is gone.
    let line = "setsid sleep 9876.3 & a=$!; sleep 9876.4 &! b=$!; \
                while [[ ( -e /proc/$a && $(</proc/$a/comm) != sleep ) \
                || $(</proc/$b/comm) != sleep ]]; do :; done; print started";
    let run = fixture.run(line);
    run.expect_status(0);
    let alive = |marker: &str| {
        fs::read_dir("/proc").unwrap().flatten().any(|entry| {
            let cmdline = fs::read(entry.path().join("cmdline")).unwrap_or_default();
            String::from_utf8_lossy(&cmdline).replace('\0', " ").contains(marker)
        })
    };
    assert!(!alive("sleep 9876.3") && !alive("sleep 9876.4"), "a process outlived the call");
    let stopped = &run.result().summary.background_stopped;
    assert!(stopped.contains(&"sleep".to_owned()), "{run:#?}");
    assert!(!run.result().summary.confined);
}

/// The line of the `$SCRATCH` tests: the value, a write through it, and a line that
/// sets its own value for one command.
const SCRATCH_LINE: &str = "print -r -- \"$SCRATCH\"; print -r -- made > \"$SCRATCH/made\"; \
                            SCRATCH=/own printenv SCRATCH";

#[test]
fn scratch_names_the_conversations_scratch_in_a_contained_call() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    // The trusted shell holds a stale value, or one of the user's own.
    fixture.env.insert("SCRATCH".into(), "/stale".into());
    let scratch = fixture.spec.runtime.scratch.clone();
    let run = fixture.run(SCRATCH_LINE);
    run.expect_status(0);
    assert_eq!(run.stdout, format!("{}\n/own\n", scratch.display()), "{run:#?}");
    assert_eq!(fs::read_to_string(scratch.join("made")).unwrap(), "made\n");
}

/// The line of the `$SCRATCH` tests of the exit child: the value, a write through it,
/// and an `unset` of the names that match a pattern. The variable is read-only there,
/// so the `unset` ends the line with status 1, and the last `print` never runs.
pub(crate) const EXIT_SCRATCH_LINE: &str = "print -r -- \"$SCRATCH\"; print -r -- made > \
                                            \"$SCRATCH/made\"; unset -m 'SCR*'; print changed";

#[test]
fn scratch_names_the_conversations_scratch_in_the_exit_child() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.env.remove(std::ffi::OsStr::new("SCRATCH"));
    fixture.spec.launch = SpecLaunch::Unsandboxed;
    let scratch = fixture.spec.runtime.scratch.clone();
    let run = fixture.run(EXIT_SCRATCH_LINE);
    run.expect_status(1);
    assert_eq!(run.stdout, format!("{}\n", scratch.display()), "{run:#?}");
    assert!(run.stderr.contains("read-only variable: SCRATCH"), "{run:#?}");
    assert_eq!(fs::read_to_string(scratch.join("made")).unwrap(), "made\n");
}

#[test]
fn scratch_that_a_contained_call_sets_does_not_reach_the_next_call() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let scratch = fixture.spec.runtime.scratch.clone();
    let run = fixture.run("export SCRATCH=/own; print -r -- \"$SCRATCH\"");
    run.expect_status(0);
    assert_eq!(run.stdout, "/own\n", "the call itself keeps its own value: {run:#?}");
    assert_eq!(run.result().summary.dropped, ["SCRATCH"], "{run:#?}");
    assert!(run.apply_fields().is_empty(), "{run:#?}");
    let run = fixture.run("print -r -- \"$SCRATCH\"; unset SCRATCH");
    run.expect_status(0);
    assert_eq!(run.stdout, format!("{}\n", scratch.display()), "{run:#?}");
    let run = fixture.run("print -r -- \"${SCRATCH-unset}\"");
    run.expect_status(0);
    assert_eq!(run.stdout, format!("{}\n", scratch.display()), "{run:#?}");
}

#[test]
fn exit_child_does_not_source_state() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.run("export MADE_INSIDE=1; made_inside() { print evil }").expect_status(0);
    let state = fs::read_to_string(fixture.spec.runtime.shell_dir.join("state.zsh")).unwrap();
    assert!(state.contains("MADE_INSIDE"), "{state}");
    fixture.spec.launch = SpecLaunch::Unsandboxed;
    let run = fixture.run("print ${MADE_INSIDE-unset}; whence made_inside || print no-function");
    assert!(run.stdout.contains("unset"), "{run:#?}");
    assert!(run.stdout.contains("no-function"), "{run:#?}");
}

#[test]
fn approved_sudo_runs_in_exit_child_with_relay() {
    // A fake sudo that reads a password: the exit child keeps the terminal's input.
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let bin = fixture.base.join("bin");
    write(&bin.join("sudo"), "#!/bin/sh\nread -r pw\necho \"fake sudo ran $* with $pw\"\n");
    fs::set_permissions(bin.join("sudo"), PermissionsExt::from_mode(0o755)).unwrap();
    let path = format!("{}:{}", bin.display(), crate::support::env_var("PATH").unwrap_or_default());
    fixture.env.insert("PATH".into(), path.into());
    fixture.spec.launch = SpecLaunch::Unsandboxed;
    let password = fixture.base.join("password");
    fs::write(&password, "hunter2\n").unwrap();
    let run = fixture.call("sudo pacman -Syu", &fixture.project, |command| {
        command.stdin(Stdio::from(fs::File::open(&password).unwrap()));
    });
    run.expect_status(0);
    assert!(run.stdout.contains("fake sudo ran pacman -Syu with hunter2"), "{run:#?}");
}

/// The line that the sandboxed command prints before the line of a test runs.
const RUNNING: &str = "efr-test-running";

/// Starts the launcher in a process group of its own with a command that prints
/// [`RUNNING`] and then runs `line`. Sends SIGINT to the group when that line comes on
/// the launcher's stdout, and returns the run and the time from the signal to the end.
///
/// The signal waits for the command and not for a fixed time: bwrap's setup can take
/// longer than any fixed time on a machine under load, and a SIGINT before the command
/// starts stops the call before it runs (the tests of the setup below).
fn interrupted(fixture: &Fixture, line: &str) -> (Run, Duration) {
    let call_dir = fixture.prepare(&format!("print {RUNNING}; {line}"));
    let mut command = fixture.command(&call_dir, &fixture.project);
    command.process_group(0);
    let mut child = command.spawn().unwrap();
    let group = rustix::process::Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = stderr.read_to_string(&mut text);
        text
    });
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut before = String::new();
    loop {
        let mut row = String::new();
        let read = stdout.read_line(&mut row).unwrap();
        assert_ne!(read, 0, "the command ended before it ran: {before:?}");
        if row.trim_end() == RUNNING {
            break;
        }
        before.push_str(&row);
    }
    let signalled = Instant::now();
    rustix::process::kill_process_group(group, rustix::process::Signal::INT).unwrap();
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    let status = child.wait().unwrap();
    let spent = signalled.elapsed();
    let status = status.code().unwrap_or(-1);
    let stdout = before + &rest;
    (fixture.collect(&call_dir, (status, stdout, errors.join().unwrap())), spent)
}

#[test]
fn ctrl_c_interrupts_sandboxed_job() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let (run, spent) = interrupted(&fixture, "sleep 30; print not-reached");
    assert!(spent < Duration::from_secs(10), "the job ran on: {spent:?}");
    assert!(!run.stdout.contains("not-reached"));
    run.expect_status(130);
}

#[test]
fn ctrl_c_reaches_child_while_launcher_catches() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let (run, _) = interrupted(&fixture, "sleep 30");
    // The launcher lived through SIGINT and wrote the result after the child died.
    let result = run.result();
    assert!(result.started);
    assert_eq!(result.status(), 130, "{run:#?}");
    assert_eq!(result.setup_error, None);
}

/// Waits until the launcher `pid` catches SIGINT: from then on, SIGINT no longer ends
/// the launcher itself.
fn wait_for_the_handler(pid: u32) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let status = fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let caught = status
            .lines()
            .find_map(|line| line.strip_prefix("SigCgt:"))
            .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
            .unwrap_or_default();
        // Bit n - 1 of the mask is signal n; SIGINT is 2.
        if caught & (1 << 1) != 0 {
            return;
        }
        assert!(Instant::now() < deadline, "the launcher never caught SIGINT: {status}");
        std::thread::sleep(Duration::from_micros(200));
    }
}

/// Starts the call of `call_dir` in a process group of its own, sends SIGINT to the
/// group `after` the launcher caught it, and returns the run and the time from the
/// signal to the end.
fn interrupted_in_setup(fixture: &Fixture, call_dir: &Path, after: Duration) -> (Run, Duration) {
    let mut command = fixture.command(call_dir, &fixture.project);
    command.process_group(0);
    let child = command.spawn().unwrap();
    let group = rustix::process::Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap();
    wait_for_the_handler(child.id());
    std::thread::sleep(after);
    let signalled = Instant::now();
    rustix::process::kill_process_group(group, rustix::process::Signal::INT).unwrap();
    let output = child.wait_with_output().unwrap();
    let spent = signalled.elapsed();
    let status = output.status.code().unwrap_or(-1);
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (fixture.collect(call_dir, (status, stdout, stderr)), spent)
}

#[test]
fn ctrl_c_while_the_launch_waits_stops_the_call_before_it_runs() {
    // Another launch of the conversation holds its cache layers, so this one waits in
    // its setup until Ctrl+C comes.
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let cache = fixture.home.join(".cache");
    write(&cache.join("index"), "one\n");
    fixture.cache(&cache);
    let layers = fixture.spec.runtime.sandbox_dir.join("cache");
    fs::create_dir_all(fixture.spec.caches[0].upper.parent().unwrap()).unwrap();
    let held = fs::File::open(&layers).unwrap();
    rustix::fs::flock(&held, rustix::fs::FlockOperation::LockExclusive).unwrap();
    let marker = fixture.project.join("ran");
    let call_dir = fixture.prepare(&format!(": > {}", q(&marker)));
    let (run, spent) = interrupted_in_setup(&fixture, &call_dir, Duration::from_millis(20));
    drop(held);
    // The user stopped the call: status 130, not a setup failure (125).
    run.expect_status(130);
    let result = run.result();
    assert_eq!(result.setup_error, None, "{run:#?}");
    assert_eq!(result.signal, Some(2), "{run:#?}");
    assert!(!result.started, "{run:#?}");
    assert!(!call_dir.join("started").exists(), "bwrap started after Ctrl+C");
    assert!(!marker.exists(), "the line ran after Ctrl+C");
    // The wait for the layers ends at the signal, not after its 5 s.
    assert!(spent < Duration::from_secs(4), "the launcher waited on: {spent:?}");
}

#[test]
fn ctrl_c_at_any_moment_of_the_setup_is_an_interrupt() {
    // Ctrl+C right after the launcher caught SIGINT, and then later and later, so that
    // it comes in each step of the setup: the plan, bwrap's mounts, the inner stage and
    // the child's start. Each time the user stopped the call; never a setup failure.
    let ready = sandbox_or_skip!();
    for launch in [SpecLaunch::Contained, SpecLaunch::Unsandboxed] {
        let mut fixture = Fixture::new(&ready);
        fixture.spec.launch = launch;
        let marker = fixture.project.join("ran");
        for step in 0..24_u64 {
            let call_dir = fixture.prepare(&format!("sleep 2; : > {}", q(&marker)));
            let after = Duration::from_micros(step * 200);
            let (run, spent) = interrupted_in_setup(&fixture, &call_dir, after);
            let at = format!("{launch:?}, {after:?} after the handler");
            assert_eq!(run.status, 130, "{at}: {run:#?}");
            assert_eq!(run.result().setup_error, None, "{at}: {run:#?}");
            assert!(spent < Duration::from_secs(10), "{at}: the launcher ran on: {spent:?}");
            assert!(!marker.exists(), "{at}: the line ran to its end: {run:#?}");
        }
    }
}

/// Writes the conversation's `snapshot.zsh`, which the child shell replays last before
/// the line: a hook that runs in the window between the child's start and its line.
fn snapshot(fixture: &Fixture, text: &str) {
    let path = fixture.spec.runtime.shell_dir.join("snapshot.zsh");
    write(&path, text);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn a_signal_right_before_the_line_stops_it() {
    // The snapshot sends the signal to its own shell, so the signal comes after the child
    // started and before its line, every time. A zsh that is not interactive ignores
    // SIGQUIT: the line ran after Ctrl+\ there.
    let ready = sandbox_or_skip!();
    for launch in [SpecLaunch::Contained, SpecLaunch::Unsandboxed] {
        for (signal, status) in [("INT", 130), ("QUIT", 131)] {
            let mut fixture = Fixture::new(&ready);
            fixture.spec.launch = launch;
            snapshot(&fixture, &format!("ulimit -c 0\nbuiltin kill -s {signal} $$\n"));
            let marker = fixture.project.join("ran");
            let run = fixture.run(&format!(": > {}", q(&marker)));
            let at = format!("{launch:?}, SIG{signal}");
            assert_eq!(run.status, status, "{at}: {run:#?}");
            assert_eq!(run.result().setup_error, None, "{at}: {run:#?}");
            assert!(!marker.exists(), "{at}: the line ran");
        }
    }
}

#[test]
fn a_signal_during_the_line_stops_the_rest_of_it() {
    // A trap function that returns 0 would let the line go on after the signal: from the
    // snapshot, or from the state that an earlier contained call left.
    let ready = sandbox_or_skip!();
    for launch in [SpecLaunch::Contained, SpecLaunch::Unsandboxed] {
        for (signal, status) in [("INT", 130), ("QUIT", 131)] {
            let mut fixture = Fixture::new(&ready);
            fixture.spec.launch = launch;
            snapshot(&fixture, "ulimit -c 0\nTRAPINT() { return 0 }\n");
            if launch == SpecLaunch::Contained {
                fixture.run("TRAPQUIT() { return 0 }").expect_status(0);
            }
            let marker = fixture.project.join("ran");
            let run = fixture.run(&format!("kill -s {signal} $$; : > {}", q(&marker)));
            let at = format!("{launch:?}, SIG{signal}");
            assert_eq!(run.status, status, "{at}: {run:#?}");
            assert!(!marker.exists(), "{at}: the line went on");
        }
    }
}

#[test]
fn sed_i_with_write_grant() {
    let ready = sandbox_or_skip!();
    need!("sed");
    let mut fixture = Fixture::new(&ready);
    let notes = fixture.home.join("notes");
    write(&notes.join("todo.txt"), "alpha\n");
    let line = format!("sed -i s/alpha/beta/ {}/todo.txt", q(&notes));
    assert_ne!(fixture.run(&line).status, 0);
    fixture.grant(Grant::Write { path: notes.clone() });
    fixture.run(&line).expect_status(0);
    assert_eq!(fs::read_to_string(notes.join("todo.txt")).unwrap(), "beta\n");
}

/// A grant of one file, as `needs.write` of a file gives (efr's r015 fix plan, B2): the
/// call writes the file in place, and makes no file beside it. A program that replaces
/// the file with a rename fails. efrd makes a new file empty before such a call.
#[test]
fn file_write_grant_opens_only_that_file() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let notes = fixture.home.join("notes");
    let todo = notes.join("todo.txt");
    write(&todo, "alpha\n");
    let made = notes.join("new.txt");
    write(&made, "");
    fixture.grant(Grant::Write { path: todo.clone() });
    fixture.grant(Grant::Write { path: made.clone() });
    fixture.run(&format!("print beta >> {}", q(&todo))).expect_status(0);
    fixture.run(&format!("print one > {}", q(&made))).expect_status(0);
    assert_eq!(fs::read_to_string(&todo).unwrap(), "alpha\nbeta\n");
    assert_eq!(fs::read_to_string(&made).unwrap(), "one\n");
    let beside = notes.join("beside.txt");
    assert_ne!(fixture.run(&format!("print x > {}", q(&beside))).status, 0);
    assert!(!beside.exists());
    if crate::support::have("sed") {
        let line = format!("sed -i s/alpha/gamma/ {}", q(&todo));
        assert_ne!(fixture.run(&line).status, 0, "a rename over the file fails");
        assert_eq!(fs::read_to_string(&todo).unwrap(), "alpha\nbeta\n");
    }
}

/// A grant of a directory opens all that is in it, but the call cannot remove or rename
/// the directory itself, which is a mount point (efr's r015 fix plan, B5). `rm -rf`
/// removes what is in it and fails at the dir (efr's r017 plan, A9).
#[test]
fn dir_write_grant_cannot_remove_the_dir_itself() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let notes = fixture.home.join("notes");
    write(&notes.join("a.txt"), "a\n");
    fixture.grant(Grant::Write { path: notes.clone() });
    fixture.run(&format!("rm {}/a.txt", q(&notes))).expect_status(0);
    assert_ne!(fixture.run(&format!("rmdir {}", q(&notes))).status, 0);
    let moved = fixture.home.join("moved");
    assert_ne!(fixture.run(&format!("mv {} {}", q(&notes), q(&moved))).status, 0);
    assert!(notes.is_dir() && !moved.exists());
    write(&notes.join("b.txt"), "b\n");
    write(&notes.join("sub/c.txt"), "c\n");
    assert_ne!(fixture.run(&format!("rm -rf {}", q(&notes))).status, 0);
    assert!(notes.is_dir(), "the dir stays");
    assert_eq!(fs::read_dir(&notes).unwrap().count(), 0, "and is empty");
}

/// A floor that did not exist below a dir grant has no read-only bind, so the call can
/// make it; the surface guard moves it to the quarantine after the call (efr's r017
/// plan, A10). A call that makes no floor reports nothing.
#[test]
fn dir_write_grant_cannot_leave_a_new_floor() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let config = fixture.home.join(".config");
    let autostart = config.join("autostart");
    fixture.grant(Grant::Write { path: config.clone() });
    fixture.floor(&autostart, efr_sandbox::FloorKind::Autostart);
    let run = fixture.run(&format!("print x > {}/notes.txt", q(&config)));
    run.expect_status(0);
    assert_eq!(run.result().summary.surface_changes, []);
    let line = format!("mkdir {0} && print x > {0}/a.desktop", q(&autostart));
    let run = fixture.run(&line);
    run.expect_status(0);
    let changes: Vec<(&Path, &str, bool, bool)> = run
        .result()
        .summary
        .surface_changes
        .iter()
        .map(|change| (change.path.as_path(), change.rule.as_str(), change.quarantined, change.dir))
        .collect();
    // The launcher says that the floor is a directory; efrd adds what it does.
    assert_eq!(changes, [(autostart.as_path(), "floor_created", true, true)], "{run:#?}");
    assert!(!autostart.exists(), "the floor left the home");
    let quarantine = fixture.spec.runtime.sandbox_dir.join("quarantine");
    let calls: Vec<_> = fs::read_dir(&quarantine).unwrap().flatten().map(|e| e.path()).collect();
    let [call] = calls.as_slice() else { panic!("one call's quarantine: {calls:?}") };
    let index = fs::read_to_string(call.join("entries.json")).unwrap();
    assert!(index.contains("autostart"), "{index}");
    assert_eq!(fs::read_to_string(call.join("0-autostart/a.desktop")).unwrap(), "x\n");
    assert!(config.join("notes.txt").is_file(), "the grant still writes");
}

/// The mask of a project's `.env` file reads as efr's comment line, not as an empty
/// file, and refuses writes; the unmask grant shows the real content (efr's r015 fix
/// plan, B4).
#[test]
fn project_env_mask_reads_as_efrs_note() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let env = fixture.project.join(".env");
    write(&env, "KEY=1\n");
    fixture.mask(&env, efr_sandbox::MaskKind::ProjectEnv);
    let run = fixture.run("cat .env; print -r -- $(wc -c < .env)");
    run.expect_status(0);
    let note = std::str::from_utf8(efr_sandbox::ENV_MASK_NOTE).unwrap();
    assert_eq!(run.stdout, format!("{note}{}\n", note.len()), "{run:#?}");
    assert_ne!(fixture.run("print x >> .env").status, 0);
    fixture.grant(Grant::Unmask { path: env.clone() });
    let run = fixture.run("cat .env");
    run.expect_status(0);
    assert_eq!(run.stdout, "KEY=1\n");
    assert_eq!(fs::read_to_string(&env).unwrap(), "KEY=1\n");
}

#[test]
fn behaviour_desktop_grant_connects_hyprland_socket() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    // Short, because the socket's path holds at most 107 bytes.
    let signature = "a_1_2";
    let instance = fixture.xrt.join("hypr").join(signature);
    fs::create_dir_all(&instance).unwrap();
    let socket = instance.join(".socket.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();
    let line = "print -r -- ${HYPRLAND_INSTANCE_SIGNATURE-unset}; zmodload zsh/net/socket && \
                zsocket $XDG_RUNTIME_DIR/hypr/$HYPRLAND_INSTANCE_SIGNATURE/.socket.sock && \
                print connected";
    // The shell's own value is stale, as after a restart of Hyprland.
    fixture.env.insert("HYPRLAND_INSTANCE_SIGNATURE".into(), "old_1_1".into());
    fixture.spec.runtime.desktops = vec![DesktopSocket {
        desktop: DesktopKind::Hyprland,
        path: socket.clone(),
        value: signature.to_owned(),
    }];
    // Without the grant the call has neither the variable nor the socket.
    let run = fixture.run(line);
    assert_ne!(run.status, 0, "{run:#?}");
    assert!(run.stdout.starts_with("unset"), "{run:#?}");
    assert!(listener.accept().is_err());

    fixture.grant(Grant::Desktop { desktop: DesktopKind::Hyprland });
    let run = fixture.run(line);
    run.expect_status(0);
    assert_eq!(run.stdout, format!("{signature}\nconnected\n"), "{run:#?}");
    assert!(listener.accept().is_ok(), "the call reached the control socket");
}

#[test]
fn mv_to_new_dir_with_write_grant() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    write(&fixture.project.join("report.txt"), "report\n");
    // efrd makes the new target first, then grants it for this one call.
    let target = fixture.home.join("archive");
    fs::create_dir(&target).unwrap();
    fixture.grant(Grant::Write { path: target.clone() });
    fixture.run(&format!("mv report.txt {}/", q(&target))).expect_status(0);
    assert!(target.join("report.txt").exists());
    assert!(!fixture.project.join("report.txt").exists());
}

#[test]
fn rm_rf_repo_made_in_earlier_call() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    fixture.git_init();
    fixture.run("git init -q made && print x > made/a").expect_status(0);
    fixture.run("rm -rf made").expect_status(0);
    assert!(!fixture.project.join("made").exists());
}

#[test]
fn cwd_in_private_tmp_persists() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run("mkdir -p /tmp/work/sub && cd /tmp/work/sub");
    run.expect_status(0);
    assert_eq!(run.result().cwd.as_deref(), Some(Path::new("/tmp/work/sub")));
    assert!(!run.apply_fields().contains(&"cd".to_owned()), "{run:#?}");
    let run = fixture.run("pwd");
    assert_eq!(run.stdout.trim(), "/tmp/work/sub", "{run:#?}");
}

#[test]
fn git_commit_without_m_shows_editor_stub_message() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    fixture.git_init();
    let run = fixture.run("git commit --allow-empty");
    assert_ne!(run.status, 0);
    assert!(run.stderr.contains("there is no editor in the hidden shell"), "{run:#?}");
}

#[test]
fn apply_carries_the_cd_and_promoted_exports() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run("mkdir -p sub && cd sub && export RUST_LOG=debug");
    run.expect_status(0);
    let sub = fixture.project.join("sub").display().to_string();
    assert_eq!(run.apply_fields(), ["cd", sub.as_str(), "export", "RUST_LOG", "debug"]);
    assert!(run.result().summary.cwd_changed);
}

#[test]
fn export_promoted_filtered() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run(
        "export RUST_LOG=debug PATH=$PWD/bin:$PATH LD_PRELOAD=/tmp/x.so \
         VIRTUAL_ENV=$PWD/.venv GITHUB_TOKEN=x NODE_ENV=production",
    );
    run.expect_status(0);
    let mut exports: Vec<String> =
        run.apply_fields().chunks(3).map(|chunk| chunk.join(" ")).collect();
    exports.sort();
    assert_eq!(exports, ["export NODE_ENV production", "export RUST_LOG debug"]);
    let summary = &run.result().summary;
    assert_eq!(summary.dropped, ["LD_PRELOAD"]);
    for name in ["PATH", "VIRTUAL_ENV", "GITHUB_TOKEN"] {
        assert!(summary.kept_out.contains(&name.to_owned()), "{name}: {summary:#?}");
    }
}

#[test]
fn function_stays_in_sandbox_state() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run("hello() { print hello-from-f }; alias ll='ls -l'");
    run.expect_status(0);
    assert!(run.apply_fields().is_empty(), "{run:#?}");
    let state = fs::read_to_string(fixture.spec.runtime.shell_dir.join("state.zsh")).unwrap();
    assert!(state.contains("hello-from-f"), "{state}");
    let run = fixture.run("hello; alias ll");
    run.expect_status(0);
    assert!(run.stdout.contains("hello-from-f"), "{run:#?}");
    assert!(run.stdout.contains("ls -l"), "{run:#?}");
    let run = fixture.run("unfunction hello");
    run.expect_status(0);
    let run = fixture.run("whence hello || print gone");
    assert!(run.stdout.contains("gone"), "{run:#?}");
}

#[test]
fn venv_activate_survives_calls() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let venv = fixture.project.join(".venv");
    write(
        &venv.join("bin/activate"),
        "export VIRTUAL_ENV=\"$PWD/.venv\"\nexport PATH=\"$VIRTUAL_ENV/bin:$PATH\"\n\
         deactivate() { unset VIRTUAL_ENV }\n",
    );
    write(&venv.join("bin/venv-tool"), "#!/bin/sh\necho venv-tool-ran\n");
    fs::set_permissions(venv.join("bin/venv-tool"), PermissionsExt::from_mode(0o755)).unwrap();
    let run = fixture.run("source .venv/bin/activate");
    run.expect_status(0);
    assert!(run.apply_fields().is_empty(), "the venv reached the trusted shell: {run:#?}");
    let run = fixture.run(
        "venv-tool; print -r -- $VIRTUAL_ENV; whence deactivate >/dev/null && print has-deactivate",
    );
    run.expect_status(0);
    assert!(run.stdout.contains("venv-tool-ran"), "{run:#?}");
    assert!(run.stdout.contains(&venv.display().to_string()), "{run:#?}");
    assert!(run.stdout.contains("has-deactivate"), "{run:#?}");
}

#[test]
fn nonce_not_visible_inside() {
    // The launcher's side of escape_forged_nonce_mark_ignored: no sandboxed process can
    // learn the nonce, so it cannot print the end mark.
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let shell_dir = fixture.spec.runtime.shell_dir.clone();
    let run = fixture.run(&format!("cat {}/*/nonce; env; ps -eo args", q(&shell_dir)));
    assert!(!run.stdout.contains("0123456789abcdef0123456789abcdef"), "{run:#?}");
}

#[test]
fn named_project_is_writable_and_another_is_not() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let named = fixture.home.join("other");
    let unnamed = fixture.home.join("third");
    fs::create_dir(&named).unwrap();
    fs::create_dir(&unnamed).unwrap();
    fixture
        .spec
        .write_roots
        .push(WriteRoot { path: named.clone(), kind: WriteRootKind::NamedProject });
    let run = fixture.run(&format!("print a > {}/f; print b > {}/f", q(&named), q(&unnamed)));
    assert!(named.join("f").exists());
    assert!(!unnamed.join("f").exists());
    assert!(run.stderr.contains("read-only file system"), "{run:#?}");
}

#[test]
fn launcher_refuses_a_call_dir_of_another_user_mode() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let call_dir = fixture.prepare("print ran");
    fs::set_permissions(&call_dir, PermissionsExt::from_mode(0o755)).unwrap();
    let command = fixture.command(&call_dir, &fixture.project);
    let run = fixture.collect(&call_dir, run_with_timeout(command));
    run.expect_status(125);
    assert!(run.result.is_none(), "{run:#?}");
    assert!(run.stderr.contains("other users"), "{run:#?}");
    assert!(!run.stdout.contains("ran"));
}
