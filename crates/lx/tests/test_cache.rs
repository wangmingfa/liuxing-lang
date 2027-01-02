//! `lx test` 测试驱动 / 文档示例接入构建缓存后的回归：
//! 同一份源码第二次 `lx test` 必须全部命中对象与链接缓存（`build-cache` 统计 0 miss），
//! 且测试结果与第一次一致。

use std::process::Command;

fn stats_lines(stderr: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for line in stderr.lines() {
        let Some(body) = line.strip_prefix("build-cache: ") else {
            continue;
        };
        let Some((hits, rest)) = body.split_once(" hit, ") else {
            continue;
        };
        let Some(misses) = rest.strip_suffix(" miss") else {
            continue;
        };
        if let (Ok(h), Ok(m)) = (hits.parse::<usize>(), misses.parse::<usize>()) {
            out.push((h, m));
        }
    }
    out
}

#[test]
fn second_test_run_hits_build_cache() {
    let root = std::env::temp_dir().join(format!("lx-test-cache-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let src = root.join("cache_test.lx");
    std::fs::write(
        &src,
        "/// ```lx\n/// println(1 + 1)\n/// ```\n#[test]\nfn unit_ok() {\n    assert_eq(2 + 2, 4)\n}\n#[test]\nfn child_sees_default_o0() {\n    let v = env(\"LX_OPT_LEVEL\").unwrap_or(\"\")\n    assert_eq(v, \"0\")\n}\n",
    )
    .unwrap();

    let run = || {
        let out = Command::new(env!("CARGO_BIN_EXE_lx"))
            .arg("test")
            .arg(&src)
            .env("LX_CACHE_ROOT", root.join("cache"))
            .env("LX_BUILD_CACHE_STATS", "1")
            .env("LX_TEST_LIVE", "0")
            .env_remove("LX_OPT_LEVEL")
            .env_remove("LX_NO_BUILD_CACHE")
            .output()
            .expect("启动 lx test 失败");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        (out.status.success(), stdout, stderr)
    };

    let (ok1, out1, err1) = run();
    assert!(
        ok1,
        "第一次 lx test 失败：\nstdout:\n{out1}\nstderr:\n{err1}"
    );
    assert!(out1.contains("test unit_ok ... ok"), "{out1}");
    assert!(out1.contains("test child_sees_default_o0 ... ok"), "{out1}");
    assert!(
        out1.lines()
            .any(|l| l.starts_with("test doc@") && l.ends_with("... ok")),
        "{out1}"
    );
    let s1 = stats_lines(&err1);
    assert!(!s1.is_empty(), "第一次应打印 build-cache 统计：\n{err1}");
    assert!(
        s1.iter().map(|(_, m)| m).sum::<usize>() > 0,
        "第一次应有未命中：{s1:?}"
    );

    let (ok2, out2, err2) = run();
    assert!(
        ok2,
        "第二次 lx test 失败：\nstdout:\n{out2}\nstderr:\n{err2}"
    );
    assert!(out2.contains("test unit_ok ... ok"), "{out2}");
    assert!(out2.contains("test child_sees_default_o0 ... ok"), "{out2}");
    assert!(
        out2.lines()
            .any(|l| l.starts_with("test doc@") && l.ends_with("... ok")),
        "{out2}"
    );
    let s2 = stats_lines(&err2);
    assert_eq!(
        s2.iter().map(|(_, m)| m).sum::<usize>(),
        0,
        "第二次应全部命中缓存：{s2:?}\nstderr:\n{err2}"
    );
    assert!(
        s2.iter().map(|(h, _)| h).sum::<usize>() > 0,
        "第二次应有命中：{s2:?}"
    );

    let _ = std::fs::remove_dir_all(&root);
}
