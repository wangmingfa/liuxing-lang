# macOS DMG 改用 ULFO（LZFSE）压缩

## 背景与验收目标

Linc 0.1.0 的 macOS 发布包 `Linc-0.1.0-macos-x86_64.dmg` 约 9 MB，希望在**不影响程序运行速度/性能、不增加打包耗时**的前提下缩小下载体积。

## 测量/复现口径

- 本机：wmf 的 Mac Pro（macOS，x86_64），`linc` 仓库 `864eace`，本地 `lx build . --locked --no-hooks` 生成的 22 MB 可执行文件。
- 对同一 staging 目录 `dist/.lx-bundle/macos/dmgroot`，分别执行：

```sh
hdiutil create -volname Linc -srcfolder dist/.lx-bundle/macos/dmgroot -ov -format UDZO /tmp/t-UDZO.dmg
hdiutil create -volname Linc -srcfolder dist/.lx-bundle/macos/dmgroot -ov -format ULFO /tmp/t-ULFO.dmg
hdiutil create -volname Linc -srcfolder dist/.lx-bundle/macos/dmgroot -ov -format UDBZ /tmp/t-UDBZ.dmg
hdiutil create -volname Linc -srcfolder dist/.lx-bundle/macos/dmgroot -ov -format ULMO /tmp/t-ULMO.dmg
```

## 现象与证据

| 格式 | 体积（字节） | 相对 UDZO | hdiutil 耗时 |
| --- | ---: | ---: | ---: |
| UDZO（zlib，原默认） | 9,043,174 | — | 5.05 s |
| ULFO（LZFSE） | 7,679,315 | -15.1% | 5.04 s |
| UDBZ（bzip2） | 7,462,453 | -17.5% | 8.06 s |
| ULMO（LZMA） | 5,753,403 | -36.4% | 11.08 s |
| UDZO + `zlib-level=9` | 8,172,284 | -9.6% | 7.07 s |

ULFO 镜像可正常 `hdiutil attach` 挂载，内含 `.app` 的 ad-hoc 签名保持有效；LZFSE 镜像要求 OS X 10.11+，而 `lx-bundle` 默认最低系统版本为 11.0，满足要求。程序二进制本身未做任何改动，运行期性能不受影响。

## 改动与效果

`crates/lx-bundle/src/macos.rs` 把 `hdiutil create` 的 `-format UDZO` 改为 `-format ULFO`。对 Linc 0.1.0 本地构建实测 DMG 从约 9.04 MB 降到 7.68 MB（-15.1%），打包阶段耗时不变。

## 失败尝试与边界

- **ULMO（LZMA）**：体积最小（5.75 MB，-36.4%），但 `hdiutil` 耗时从 5 s 增到 11 s，不满足「构建速度不受影响」，未采用。
- **UDBZ / 提高 zlib level**：都能再省一点，但打包耗时分别增加约 3 s / 2 s，同样不采用。
- **`strip -x` 去符号**：二进制减少约 1.3 MB，但符号表压缩率很高，DMG 只减少几十 KB，收益不抵丢失本地符号名的代价，未采用。
- **`LX_OPT_LEVEL=s`**：linc 可执行文件从约 22.1 MB 降到 21.0 MB（仅 -5%），编译时间明显变长，且可能影响运行期性能，未采用。
- **去掉 hot/图标函数的 `optnone`**：单独用 clang `-O1` 编译整份生成的 `main.c` 实验，取消 `LX_HOT_NOOPT` 后目标文件 `__TEXT` 反而从 23.8 MB 增到 29.2 MB、编译时间从 146 s 增到 234 s，说明保持 `optnone` 既省编译时间也更小，不能靠优化这些函数缩包。
- **删掉 bundle 内重复的 `assets` 资源**：icns 已压缩，实测 DMG 仅减少几 KB～几十 KB，收益很小且会改动应用图标路径逻辑，未采用。

## 后续可复用清单

- 想同时压缩“下载体积”且不增加构建耗时：优先选 ULFO，而不是 ULMO/bzip2。
- 改 `lx-bundle` 的 macOS 压缩格式后，记得同步 `docs/tutorial/24.build.md` 的 macOS 产物说明。
