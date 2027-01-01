//! git 仓库依赖：解析、缓存、`lx.lock` 锁定与 `--locked` 校验。
//!
//! 覆盖：
//! - 默认 HEAD / branch / tag / rev 解析，锁文件记录 commit 与 ref
//! - 重复构建沿用锁定 commit（上游新增提交也不漂移），`--locked` 通过
//! - `--locked` 下缺锁/ref 变化报 `LX0293`
//! - 缓存命中后无 git / 离线也能构建；git 不可用且无缓存报 `LX0300`
//! - `lx check` 只读锁文件、不写 `lx.lock`
//! - 传递 git 依赖同样锁定

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn pstr(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .current_dir(dir)
        .args(args)
        .output()
        .expect("git 仓库依赖测试需要本机有 git");
    assert!(
        out.status.success(),
        "git {:?} 失败：{}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn init_repo(dir: &Path) {
    std::fs::create_dir_all(dir).expect("建仓库目录失败");
    git(dir, &["init", "-q"]);
    git(dir, &["checkout", "-q", "-b", "main"]);
    git(dir, &["config", "user.email", "lx@example.com"]);
    git(dir, &["config", "user.name", "lx-test"]);
}

fn commit_files(dir: &Path, msg: &str) -> String {
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", msg]);
    git(dir, &["rev-parse", "HEAD"])
}

struct Fixture {
    root: PathBuf,
    repo: PathBuf,
    app: PathBuf,
    cache: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let root = std::env::temp_dir().join(format!("lx-gitdeps-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let repo = root.join("repo");
        let app = root.join("app");
        let cache = root.join("cache");
        std::fs::create_dir_all(&app).expect("建 app 目录失败");
        std::fs::create_dir_all(&cache).expect("建缓存目录失败");
        init_repo(&repo);
        Fixture {
            root,
            repo,
            app,
            cache,
        }
    }

    fn write_dep(&self, msg: &str) -> String {
        std::fs::write(
            self.repo.join("lx.toml"),
            "[package]\nname = \"greeter\"\nversion = \"0.1.0\"\nkind = \"lib\"\n",
        )
        .unwrap();
        std::fs::write(
            self.repo.join("lib.lx"),
            format!("pub fn greet(who: str): str {{\n    \"{msg} \" + who\n}}\n"),
        )
        .unwrap();
        commit_files(&self.repo, msg)
    }

    fn write_app(&self, dep_line: &str) {
        std::fs::write(
            self.app.join("lx.toml"),
            format!(
                "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"bin\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[deps]\ngreeter = {dep_line}\n"
            ),
        )
        .unwrap();
        std::fs::write(
            self.app.join("main.lx"),
            "use greeter::greet;\n\nfn main() {\n    println(greet(\"lx\"))\n}\n",
        )
        .unwrap();
    }

    fn git_url(&self) -> String {
        pstr(&self.repo)
    }

    fn lx(&self, args: &[&str], extra: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_lx"));
        cmd.args(args)
            .current_dir(&self.app)
            .env("LX_GIT_CACHE_DIR", &self.cache)
            .env_remove("LX_GIT");
        for (k, v) in extra {
            cmd.env(k, v);
        }
        cmd.output().expect("启动 lx 失败")
    }

    fn lock_text(&self) -> String {
        std::fs::read_to_string(self.app.join("lx.lock")).unwrap_or_default()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).to_string()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

#[test]
fn resolves_head_and_locks_commit() {
    let f = Fixture::new("head");
    let c1 = f.write_dep("hi");
    f.write_app(&format!("{{ git = \"{}\" }}", f.git_url()));

    let run = f.lx(&["run", "main.lx"], &[]);
    assert!(run.status.success(), "stderr：{}", err(&run));
    assert_eq!(out(&run).trim(), "hi lx");

    let lock = f.lock_text();
    assert!(
        lock.contains(&format!("git = \"{}\"", f.git_url())),
        "{lock}"
    );
    assert!(lock.contains(&format!("commit = \"{c1}\"")), "{lock}");
    assert!(!lock.contains("branch ="), "{lock}");
    assert!(!lock.contains("tag ="), "{lock}");
    assert!(!lock.contains("path ="), "git 条目不该写缓存路径：{lock}");

    // --locked 在锁一致时通过
    let locked = f.lx(&["build", "--locked", "main.lx"], &[]);
    assert!(locked.status.success(), "stderr：{}", err(&locked));

    // 上游新增提交：不加 --locked 也沿用锁定的 commit（可复现），--locked 仍通过
    let c2 = f.write_dep("hello");
    assert_ne!(c1, c2);
    let again = f.lx(&["run", "main.lx"], &[]);
    assert!(again.status.success(), "stderr：{}", err(&again));
    assert_eq!(out(&again).trim(), "hi lx", "应沿用锁定 commit");
    assert!(
        f.lock_text().contains(&format!("commit = \"{c1}\"")),
        "{}",
        f.lock_text()
    );
    let locked2 = f.lx(&["build", "--locked", "main.lx"], &[]);
    assert!(locked2.status.success(), "stderr：{}", err(&locked2));
}

#[test]
fn resolves_branch_tag_and_rev() {
    let f = Fixture::new("refs");
    let c1 = f.write_dep("one");
    git(&f.repo, &["tag", "-a", "v1.0.0", "-m", "release"]);
    let c2 = f.write_dep("two");
    assert_ne!(c1, c2);

    // branch
    f.write_app(&format!(
        "{{ git = \"{}\", branch = \"main\" }}",
        f.git_url()
    ));
    let o = f.lx(&["run", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    assert_eq!(out(&o).trim(), "two lx");
    let lock = f.lock_text();
    assert!(lock.contains("branch = \"main\""), "{lock}");
    assert!(lock.contains(&format!("commit = \"{c2}\"")), "{lock}");

    // annotated tag 应剥到 commit
    f.write_app(&format!(
        "{{ git = \"{}\", tag = \"v1.0.0\" }}",
        f.git_url()
    ));
    let o = f.lx(&["run", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    assert_eq!(out(&o).trim(), "one lx");
    let lock = f.lock_text();
    assert!(lock.contains("tag = \"v1.0.0\""), "{lock}");
    assert!(lock.contains(&format!("commit = \"{c1}\"")), "{lock}");
    assert!(
        !lock.contains("branch ="),
        "ref 变化后旧条目应被替换：{lock}"
    );

    // rev 支持完整与短 commit
    f.write_app(&format!(
        "{{ git = \"{}\", rev = \"{}\" }}",
        f.git_url(),
        &c1[..7]
    ));
    let o = f.lx(&["run", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    assert_eq!(out(&o).trim(), "one lx");
    let lock = f.lock_text();
    assert!(lock.contains(&format!("rev = \"{}\"", &c1[..7])), "{lock}");
    assert!(lock.contains(&format!("commit = \"{c1}\"")), "{lock}");
}

#[test]
fn locked_rejects_missing_or_drifted_lock() {
    let f = Fixture::new("locked");
    let c1 = f.write_dep("one");
    f.write_app(&format!(
        "{{ git = \"{}\", branch = \"main\" }}",
        f.git_url()
    ));

    // 没有锁文件：--locked 直接 LX0293
    let o = f.lx(&["build", "--locked", "main.lx"], &[]);
    assert_eq!(o.status.code(), Some(2), "stderr：{}", err(&o));
    assert!(err(&o).contains("LX0293"), "{}", err(&o));

    // 先生成锁文件
    let o = f.lx(&["build", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    assert!(f.lock_text().contains(&format!("commit = \"{c1}\"")));

    // 清单 ref 变化 → --locked 报 LX0293
    f.write_app(&format!("{{ git = \"{}\", tag = \"nope\" }}", f.git_url()));
    let o = f.lx(&["build", "--locked", "main.lx"], &[]);
    assert_eq!(o.status.code(), Some(2), "stderr：{}", err(&o));
    assert!(err(&o).contains("LX0293"), "{}", err(&o));

    // 版本要求变化（仍满足实际版本）→ 锁文件文本不一致，同样 LX0293
    f.write_app(&format!(
        "{{ git = \"{}\", branch = \"main\", version = \">=0.1, <0.2\" }}",
        f.git_url()
    ));
    let o = f.lx(&["build", "--locked", "main.lx"], &[]);
    assert_eq!(o.status.code(), Some(2), "stderr：{}", err(&o));
    assert!(err(&o).contains("LX0293"), "{}", err(&o));
}

#[test]
fn offline_build_uses_cache_without_git_and_missing_git_is_clear() {
    let f = Fixture::new("offline");
    f.write_dep("hi");
    f.write_app(&format!("{{ git = \"{}\" }}", f.git_url()));
    let o = f.lx(&["build", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));

    // 缓存命中 + 锁定 commit：即使 git 不可用也能构建
    let o = f.lx(
        &["build", "--locked", "main.lx"],
        &[("LX_GIT", "/definitely/not/a/git-binary")],
    );
    assert!(o.status.success(), "stderr：{}", err(&o));

    // 无缓存且 git 不可用：明确 LX0300
    let fresh_cache = f.root.join("fresh-cache");
    let o = f.lx(
        &["check", "main.lx"],
        &[
            ("LX_GIT", "/definitely/not/a/git-binary"),
            ("LX_GIT_CACHE_DIR", fresh_cache.to_str().unwrap()),
        ],
    );
    assert_eq!(o.status.code(), Some(2), "stderr：{}", err(&o));
    let e = err(&o);
    assert!(e.contains("LX0300"), "{e}");
    assert!(e.contains("git"), "{e}");
}

#[test]
fn check_reads_lock_but_does_not_write_it() {
    let f = Fixture::new("check");
    f.write_dep("hi");
    f.write_app(&format!("{{ git = \"{}\" }}", f.git_url()));
    let o = f.lx(&["check", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    assert!(!f.app.join("lx.lock").exists(), "lx check 不该写 lx.lock");

    // build 写锁后 check 仍通过
    let o = f.lx(&["build", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    let o = f.lx(&["check", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
}

#[test]
fn transitive_git_dependency_is_resolved_and_locked() {
    let f = Fixture::new("transitive");
    // 底层库 bee
    let bee = f.root.join("bee");
    init_repo(&bee);
    std::fs::write(
        bee.join("lx.toml"),
        "[package]\nname = \"bee\"\nversion = \"0.1.0\"\nkind = \"lib\"\n",
    )
    .unwrap();
    std::fs::write(
        bee.join("lib.lx"),
        "pub fn word(): str {\n    \"world\"\n}\n",
    )
    .unwrap();
    let bee_commit = commit_files(&bee, "bee");

    // 中间库 ay 通过 git 依赖 bee
    let ay = f.root.join("ay");
    init_repo(&ay);
    std::fs::write(
        ay.join("lx.toml"),
        format!(
            "[package]\nname = \"ay\"\nversion = \"0.1.0\"\nkind = \"lib\"\n\n[deps]\nbee = {{ git = \"{}\" }}\n",
            pstr(&bee)
        ),
    )
    .unwrap();
    std::fs::write(
        ay.join("lib.lx"),
        "pub fn hello(): str {\n    \"hello \" + bee::word()\n}\n",
    )
    .unwrap();
    let ay_commit = commit_files(&ay, "ay");

    // app → ay(git) → bee(git)
    std::fs::write(
        f.app.join("lx.toml"),
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\nkind = \"bin\"\n\n[[bin]]\nname = \"app\"\npath = \"main.lx\"\n\n[deps]\nay = {{ git = \"{}\" }}\n",
            pstr(&ay)
        ),
    )
    .unwrap();
    std::fs::write(
        f.app.join("main.lx"),
        "use ay::hello;\n\nfn main() {\n    println(hello())\n}\n",
    )
    .unwrap();

    let o = f.lx(&["run", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
    assert_eq!(out(&o).trim(), "hello world");

    let lock = f.lock_text();
    assert!(lock.contains(&format!("git = \"{}\"", pstr(&ay))), "{lock}");
    assert!(
        lock.contains(&format!("git = \"{}\"", pstr(&bee))),
        "{lock}"
    );
    assert!(
        lock.contains(&format!("commit = \"{ay_commit}\"")),
        "{lock}"
    );
    assert!(
        lock.contains(&format!("commit = \"{bee_commit}\"")),
        "{lock}"
    );

    let o = f.lx(&["build", "--locked", "main.lx"], &[]);
    assert!(o.status.success(), "stderr：{}", err(&o));
}

#[test]
fn git_dependency_ffi_is_collected() {
    let f = Fixture::new("ffi");
    std::fs::create_dir_all(f.repo.join("ffi")).unwrap();
    std::fs::write(
        f.repo.join("ffi/add.c"),
        "int gd_add(int a, int b) { return a + b; }\n",
    )
    .unwrap();
    std::fs::write(
        f.repo.join("lx.toml"),
        "[package]\nname = \"greeter\"\nversion = \"0.1.0\"\nkind = \"lib\"\n\n[[ffi]]\nsource = \"ffi/add.c\"\ncflags = [\"-std=c99\"]\n",
    )
    .unwrap();
    std::fs::write(
        f.repo.join("lib.lx"),
        "#[ffi(symbol = \"gd_add\")]\npub extern fn add(a: i32, b: i32): i32;\n\npub fn greet(who: str): str {\n    to_string(add(40, 2)) + \" \" + who\n}\n",
    )
    .unwrap();
    commit_files(&f.repo, "ffi dep");
    f.write_app(&format!("{{ git = \"{}\" }}", f.git_url()));

    let run = f.lx(&["run", "main.lx"], &[]);
    assert!(run.status.success(), "stderr：{}", err(&run));
    assert_eq!(out(&run).trim(), "42 lx");
}
