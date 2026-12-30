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
    println(*{ let g = m.lock(); g })

    let rw = RwLock::new(5)
    {
        let r = rw.read()
        println(*r)
    }
    {
        let w = rw.write()
        *w = *w + 2
    }
    println(*{ let r = rw.read(); r })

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
