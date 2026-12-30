//! 同步并发原语回归：Mutex / RwLock / Condvar / Once / OnceLock / 原子类型。

use std::path::PathBuf;
use std::process::Command;

#[test]
fn sync_primitives_basic() {
    let dir: PathBuf = std::env::temp_dir().join(format!("lx-sync-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("sync.lx");
    std::fs::write(
        &entry,
        r#"use core::sync::Mutex
use core::sync::RwLock
use core::sync::Condvar
use core::sync::Once
use core::sync::OnceLock
use core::sync::AtomicI64
use core::sync::AtomicBool
use core::sync::MemOrder

fn main() {
    let m = Mutex::new(10)
    {
        let g = m.lock()
        *g = *g + 1
    }
    { let g = m.lock(); println(*g) }

    let rw = RwLock::new(5)
    {
        let r = rw.read()
        println(*r)
    }
    {
        let w = rw.write()
        *w = *w + 2
    }
    { let r = rw.read(); println(*r) }

    let cv = Condvar::new()
    let mm = Mutex::new(false)
    let ready = Once::new()
    let count = AtomicI64::new(0)
    let flag = AtomicBool::new(false)

    let cv2 = cv
    let mm2 = mm
    let ready2 = ready
    let handle = spawn_thread {
        ready2.call_once(() => { println("init") })
        let g = mm2.lock()
        *g = true
        cv2.notify_one()
    }
    {
        let mut g = mm.lock()
        let g2 = cv.wait(g)
        println(*g2)
    }
    let joined = handle.await

    let old = count.fetch_add(1, MemOrder::SeqCst)
    println(old)
    println(count.load(MemOrder::SeqCst))
    println(flag.swap(true, MemOrder::SeqCst))
    println(flag.load(MemOrder::SeqCst))

    let ol: OnceLock<i64> = OnceLock::new()
    println(ol.is_set())
    println(ol.set(33))
    println(ol.set(44))
    println(*ol.get())

    let expected = 1_i64
    println(count.compare_exchange(expected, 100, MemOrder::SeqCst, MemOrder::Relaxed))
    println(count.load(MemOrder::Relaxed))
}
"#,
    )
    .expect("写测试源码失败");
    let cache = dir.join("cache");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("LX_CACHE_ROOT", &cache)
        .output()
        .expect("启动 lx 失败");
    assert!(
        out.status.success(),
        "lx run 失败: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let want = "11\n5\n7\ninit\ntrue\n0\n1\nfalse\ntrue\nfalse\ntrue\nfalse\n33\n1\n100\n";
    assert_eq!(stdout, want);
    let _ = std::fs::remove_dir_all(&dir);
}

fn run_sync_program(tag: &str, src: &str) -> (bool, String, String) {
    let dir = std::env::temp_dir().join(format!("lx-sync-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let entry = dir.join("main.lx");
    std::fs::write(&entry, src).expect("写测试源码失败");
    let cache = dir.join("cache");
    let out = Command::new(env!("CARGO_BIN_EXE_lx"))
        .arg("run")
        .arg(&entry)
        .env("LX_CACHE_ROOT", &cache)
        .output()
        .expect("启动 lx 失败");
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
        String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
    )
}

#[test]
fn sync_primitives_try_guards_wait_until_and_oncelock() {
    let src = r###"use core::sync::Mutex
use core::sync::RwLock
use core::sync::Condvar
use core::sync::OnceLock
use core::sync::AtomicI64
use core::sync::AtomicBool
use core::sync::MemOrder

fn main() {
    // match try_lock 后自动解锁：同一线程随后还能再次拿到锁
    let m = Mutex::new(1)
    match m.try_lock() {
        Some(g) => { *g = *g + 5 }
        None => { println("unexpected none 1") }
    }
    match m.try_lock() {
        Some(g) => { println(*g) }
        None => { println("unexpected none 2") }
    }

    // 持锁期间 try_lock 失败，不破坏已有锁
    {
        let g = m.lock()
        *g = 8
        match m.try_lock() {
            Some(_) => { println("unexpected some 3") }
            None => { println("busy") }
        }
    }
    match m.try_lock() {
        Some(g) => { println(*g) }
        None => { println("unexpected none 4") }
    }

    // RwLock try_read / try_write 的 match 绑定清理
    let rw = RwLock::new(10)
    match rw.try_read() {
        Some(r) => { println(*r) }
        None => { println("unexpected none rw1") }
    }
    match rw.try_write() {
        Some(w) => { *w = 20 }
        None => { println("unexpected none rw2") }
    }
    match rw.try_write() {
        Some(w) => { println(*w) }
        None => { println("unexpected none rw3") }
    }

    // Condvar wait_until
    let cm = Mutex::new(0_i64)
    let cv = Condvar::new()
    let started = AtomicBool::new(false)
    let cm2 = cm
    let cv2 = cv
    let started2 = started
    let h = spawn_thread {
        started2.store(true, MemOrder::SeqCst)
        let g = cm2.lock()
        let g2 = cv2.wait_until(g, (x: &i64) => *x == 1)
        println(*g2)
    }
    while !started.load(MemOrder::SeqCst) {}
    {
        let g = cm.lock()
        *g = 1
        cv.notify_one()
    }
    let _ = h.await

    // Condvar wait_until_timeout：无人唤醒，超时后仍持有锁
    let tm = Mutex::new(false)
    let tcv = Condvar::new()
    {
        let g = tm.lock()
        let g2 = tcv.wait_until_timeout(g, 25, (x: &bool) => *x)
        println(*g2)
        println(tm.is_locked())
    }
    println(tm.is_locked())

    // OnceLock::with_or_init 并发只初始化一次
    let ol: OnceLock<i64> = OnceLock::new()
    let init_count = AtomicI64::new(0)
    let ol1 = ol
    let ic1 = init_count
    let h1 = spawn_thread {
        println(ol1.with_or_init(
            () => {
                ic1.fetch_add(1, MemOrder::SeqCst)
                7
            },
            (x: &i64) => *x,
        ))
    }
    let ol2t = ol
    let ic2 = init_count
    let h2 = spawn_thread {
        println(ol2t.with_or_init(
            () => {
                ic2.fetch_add(1, MemOrder::SeqCst)
                7
            },
            (x: &i64) => *x,
        ))
    }
    let ol3t = ol
    let ic3 = init_count
    let h3 = spawn_thread {
        println(ol3t.with_or_init(
            () => {
                ic3.fetch_add(1, MemOrder::SeqCst)
                7
            },
            (x: &i64) => *x,
        ))
    }
    let ol4t = ol
    let ic4 = init_count
    let h4 = spawn_thread {
        println(ol4t.with_or_init(
            () => {
                ic4.fetch_add(1, MemOrder::SeqCst)
                7
            },
            (x: &i64) => *x,
        ))
    }
    let _ = h1.await
    let _ = h2.await
    let _ = h3.await
    let _ = h4.await
    println("init_count")
    println(init_count.load(MemOrder::SeqCst))

    // init panic 回滚后可重试；access panic 不回滚
    let ol2: OnceLock<i64> = OnceLock::new()
    let fails = AtomicI64::new(0)
    let f2 = fails
    let r1 = ol2.with_or_init(
        () => {
            f2.fetch_add(1, MemOrder::SeqCst)
            panic("init-fail")
        },
        (v: &i64) => *v,
    ) catch { -1 }
    print("r1  ")
    println(r1)
    print("set1  ")
    println(ol2.is_set())
    let r2 = ol2.with_or_init(
        () => {
            f2.fetch_add(1, MemOrder::SeqCst)
            42
        },
        (v: &i64) => *v,
    ) catch { -2 }
    print("r2  ")
    println(r2)
    print("fails  ")
    println(fails.load(MemOrder::SeqCst))

    let ol3: OnceLock<i64> = OnceLock::new()
    let r3 = ol3.with_or_init(() => 99, (v: &i64): i64 => { panic("access-fail") }) catch { -3 }
    print("r3  ")
    println(r3)
    print("set3  ")
    println(ol3.is_set())
    print("val3  ")
    println((*ol3.get()))
    let r4 = ol3.with_or_init(() => 88, (v: &i64) => *v) catch { -4 }
    println("r4")
    println(r4)
}
"###;
    let (ok, stdout, stderr) = run_sync_program("advanced", src);
    assert!(ok, "lx run 失败:\n{stderr}");
    let want = "6\nbusy\n8\n10\n20\n1\nfalse\ntrue\nfalse\n7\n7\n7\n7\ninit_count\n1\nr1  -1\nset1  false\nr2  42\nfails  2\nr3  -3\nset3  true\nval3  99\nr4\n99\n";
    assert_eq!(stdout, want, "stderr:\n{stderr}");
}

#[test]
fn sync_try_guard_or_and_guarded_match() {
    let src = r###"use core::sync::Mutex

fn main() {
    let m = Mutex::new(1)
    // or 解包 try_lock 得到的 Guard 也应自动解锁
    {
        let g = m.try_lock() or { panic("unexpected none or") }
        *g = *g + 2
    }
    match m.try_lock() {
        Some(g) => { println(*g) }
        None => { println("unexpected none after or") }
    }
    // 带守卫的 match：守卫命中时锁在分支结束释放，守卫失败时也不得泄漏锁
    match m.try_lock() {
        Some(g) if *g > 100 => { println("unexpected guard hit") }
        Some(g) if *g > 0 => {
            *g = *g + 3
            println("guard hit")
        }
        Some(_) => { println("unexpected other") }
        None => { println("unexpected none guard") }
    }
    match m.try_lock() {
        Some(g) if *g == 6 => {
            println("after guard")
            println(*g)
        }
        Some(_) => { println("unexpected value") }
        None => { println("unexpected none after guard") }
    }
}"###;
    let (ok, stdout, stderr) = run_sync_program("guard-match", src);
    assert!(ok, "lx run 失败:\n{stderr}");
    assert_eq!(
        stdout, "3\nguard hit\nafter guard\n6\n",
        "stderr:\n{stderr}"
    );
}

#[test]
fn sync_guard_escape_and_readonly_modification_are_rejected() {
    let dir = std::env::temp_dir().join(format!("lx-sync-diag-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建临时目录失败");
    let cases: &[(&str, &str, &str)] = &[
        (
            "alias",
            "use core::sync::Mutex\nfn main() { let m = Mutex::new(1); let g = m.lock(); let h = g; println(*h) }\n",
            "E0510",
        ),
        (
            "tail",
            "use core::sync::Mutex\nfn main() { let m = Mutex::new(1); let v = { let g = m.lock(); g }; println(*v) }\n",
            "E0510",
        ),
        (
            "closure",
            "use core::sync::Mutex\nfn main() { let m = Mutex::new(1); let g = m.lock(); let f = () => { println(*g) }; f() }\n",
            "E0510",
        ),
        (
            "helper",
            "use core::sync::Mutex\nfn inc(x: &mut i32) { *x = *x + 1 }\nfn main() { let m = Mutex::new(1); let g = m.lock(); inc(g) }\n",
            "E0510",
        ),
        (
            "readonly",
            "use core::sync::RwLock\nfn main() { let rw = RwLock::new(1); let r = rw.read(); *r = 2 }\n",
            "LX0204",
        ),
        (
            "try_or_return",
            "use core::sync::Mutex\nfn bad(m: Mutex<i32>): &mut i32 { let g = m.try_lock() or { panic(\"none\") }; return g }\nfn main() { let m = Mutex::new(1); let _ = bad(m) }\n",
            "E0510",
        ),
    ];
    for (i, (name, src, want)) in cases.iter().enumerate() {
        let entry = dir.join(format!("{i}-{name}.lx"));
        std::fs::write(&entry, src).expect("写诊断源码失败");
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("check")
            .arg(&entry)
            .env("LX_CHECK_CACHE_DIR", dir.join("check-cache"))
            .output()
            .expect("启动 lx 失败");
        let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        assert!(!out.status.success(), "{name} 应当报错，实际通过");
        assert!(
            stderr.contains(want),
            "{name} 期望诊断 {want}，实际：\n{stderr}"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
