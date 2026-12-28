# 全局变量中的 Ptr 字段不能按值移出；drain 时不要边 pop 边 push 回同一 Vec

- **日期**：2026-12-28
- **场景**：`packages/linc/async_proc.lx` 用全局槽位表 `let mut async_proc_slots: Vec<AsyncProcSlot>` 保存子进程 `Ptr<()>` 句柄；`packages/lxui/async_job.lx` 的 `async_jobs_poll`/`cancel_slot`/`cancel_all` 需要遍历任务 Vec，未完成任务保留、已完成移除。

## 坑 1：`let p = global_vec[i].handle`（Ptr 字段）报 LX0374

**现象**：`lx check packages/linc/async_proc.lx` 报 4 个
`LX0374: 不能从全局变量 async_proc_slots 按值移出 Ptr<()> 类型的值`，位置都在：
```lx
let p = async_proc_slots[idx as usize].handle
```
**误试**：改成 `proc_read(&async_proc_slots[idx].handle, ...)` 又报 `LX0211 期望 Ptr<()>，实际 &Ptr<()>`（extern 形参不接受引用）。

**结论**：全局变量里的非 Copy `Ptr<()>` 字段不能先绑定到局部变量再传出；但可以把字段访问表达式**直接写在调用实参位置**，由编译器按借用/值语义处理：
```lx
let n = proc_read(async_proc_slots[idx as usize].handle, &mut buf[..], 0i32)
let code = proc_exit_code(async_proc_slots[ui].handle) as i64
let _ = proc_close(async_proc_slots[ui].handle)
```
需要修改字段时直接对 `global_vec[i].handle = null` / `.used = false` 赋值即可。
教训：错误提示里的「请用字段/下标/方法访问」就是字面意思——别先 `let` 出来。

## 坑 2：pop 后未完成又 push 回同一个 Vec → 死循环/重复推进

**现象**：`async_jobs_poll` 初版写：
```lx
while jobs.jobs.len() > 0usize {
    let job = jobs.jobs.pop()  // Some
    if 还没完成 { jobs.jobs.push(job) }  // 想保留到下一帧
}
```
已在 Vec 末尾的任务被 pop 后又 push 到末尾，下一轮 `len() > 0` 永远成立；即使不是死循环，也会在同一帧反复推进同一个任务（多读多次/重复产出完成事件）。`cancel_slot`/`cancel_all` 同样有该问题。

**修复**：用固定计数遍历 + 本地 `keep: Vec<AsyncJob>` 暂存未完成任务，循环结束后一次性写回：
```lx
let mut remaining = jobs.jobs.len()
let mut keep: Vec<AsyncJob> = Vec::new()
while remaining > 0usize {
    remaining = remaining - 1usize
    match jobs.jobs.pop() {
        Some(job) => { if 未完成 { keep.push(job) } else { /* 处理完成 */ } }
        None => {}
    }
}
jobs.jobs = keep
```
**验证**：`packages/lxui/examples/async_job_demo` 覆盖多帧存活、同槽覆盖取消、显式取消与 `cancel_all`，输出 `async_job_demo=ok`；`interaction_check` 与 `lx check packages/linc` 通过。
