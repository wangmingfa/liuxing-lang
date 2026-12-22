# 非法词法的 check 反例

这里存放**故意写非法词法**、无法通过 `lx fmt` 的反例：`examples/check_fail/` 受
`lx fmt --check $(find examples -name "*.lx")` 门禁约束，词法层就报错的用例放不进去。
目前只有 LX0275（标识符含 `__`）。

判定机制与 `examples/check_fail/` 完全相同：源文件旁带专属标记的 `.snap` 锁定期望诊断，
`lx check tests/check_fail/` 逐字节比对，由 `check_snapshots.rs` 纳入门禁。

```sh
lx check tests/check_fail/
# 新增：touch tests/check_fail/xxx.lx.snap && lx check --update tests/check_fail/xxx.lx
```
