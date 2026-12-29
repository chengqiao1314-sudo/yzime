# 影子输入法原生重写（Yzime Native）

影子输入法（AHK 版）的原生重写项目。目标是保留其“绿色免安装、不注册系统、词库/配置生态兼容”的定位，
同时把输入热路径（按键 → 检索 → 候选 → 上屏）改为原生实现，解决原版卡顿、假死、钩子超时等问题。

## 当前阶段

阶段 1（M1）：绿色模式核心

- 64 位单 exe，零运行时依赖
- 低级键盘钩子（`WH_KEYBOARD_LL`），钩子回调不做重活
- 9 种拼音方案：全拼、小鹤/自然码/微软/搜狗/加加/ABC/小月/大牛双拼；简拼、模糊音
- 9 种形码方案：五笔 98/86、小鹤音形、郑码、仓颉、新世纪、形意检字法、现代五笔、五笔画
- 紧凑 mmap 词典（由影子 `ciku.db` 全量表 / `ciku_extend.db` 转换）
- 分层窗口候选框（GDI，资源复用）
- `SendInput` Unicode 上屏
- 读取 `Data/Yzime.ini` 的基础配置

阶段 2（M2，进行中）：

- 用户层 `Data/user.yzu`（`key\tvalue\tweight` 文本，启动加载、查询合并）
- 自学习（组词记忆）：连续选词（≥2 个）且总词长 <9 时自动记住新词，权重取 `max(5000, 同简拼最大权重+1)`；
  5 秒内按 `Backspace` 可撤销刚学的词
- 动态调频（`Wordfrequency=1` 开启）：`decfre` 重码词降频、`fixedword` 字频固定、`Tofirst` 一次到顶
- 写盘走后台线程 + 临时文件 rename 原子替换，不阻塞输入
- 简繁转换（`Traditional=1` + `Data/@s2t.txt`）
- 辅助码（`fuzhuma=1` + `Data/@fzm.txt`）：输入 `拼音\辅助码` 过滤候选，如 `zhongguo\ak` → 中国
- 自定义短语（`Data/customs.txt`，`key\tvalue[\tcomment]`）与符号命令（`Data/symbol.txt`）：`\` + 分类码，如 `\jt` → 箭头
- 五笔方案（`Inputscheme=wubi98|wubi86`，词典 `Data/wubi98.yzd` / `wubi86.yzd`）
- 常用设置面板（悬浮/托盘右键「设置…」）：方案、候选字体/字号、每页候选数、简繁/辅助码/模糊音、
  自学习/动态调频/重码降频/字频固定/一次到顶、悬浮与托盘图标显隐；保存写回 `Data/Yzime.ini` 并热重载（无需重启）
- 外观/皮肤（设置面板「外观…」）：候选框水平/垂直内边距、候选间距、高亮内边距、行内留白、行间距、边框宽度（0-6），
  以及背景/文字/高亮背景/高亮文字/编码/边框 6 种颜色；保存后立即重建候选窗并写回 `[GuiStyle]`
- 英文临时模式与中英混输：`'` 引导临时英文模式，按 `English.yzd`（111,355 词）前缀补全、精确匹配优先、
  其余按词频排序，英文标点半角输出；无法解析/无匹配的英文回退为原始输入候选（`Raw`），候选窗保持显示
- 形码增强：四码无重码自动上屏（`FourCodeCommit`）、`z` 引导临时拼音（`ZGuidePinyin`）
- 输入增强：编码回改（`←/→`、`Ctrl+A-Z` 定位）、标点顶屏、自定义中文标点 `Data/@punct.txt`、
  自定义短语备注语义（位置编号、`000` 自动上屏、`{}` 模拟按键）
- 词库管理（设置面板「词库管理…」窗口 + `yzime-cli words` 子命令）：
  - 导入文本/TSV（`key\tvalue[\tweight]` 或 `key=value[=weight]`）与影子 `ciku.db`（内置纯 Rust 只读 SQLite 解析，无第三方依赖）；
  - 按当前方案规范化编码（`ceshi` → `ce'shi`，双拼按方案还原），合并进用户层 `Data/user.yzu`：同词取高权重，基础词典已有且权重不低于导入值的跳过；
  - 整理：清理无效/低权重条目、合并重复；查找支持 `*`/`?` 通配；新建/编辑/删除/撤销（最近 10 次）；导出 TSV；写盘前自动备份 `user.yzu.bak`，临时文件 + rename 原子替换；
  - 快捷造词 `Ctrl+=`；输入中 `Ctrl+0-9` 置顶、`Ctrl+Alt+0-9` 删除候选（用户层权重 0 屏蔽标记）；
  - 导入/整理/删除后热重载引擎（无需重启）
- 词库导出工具 `tools/export_shadow.py`（影子 SQLite 表 → 文本/TSV，含全量 pinyin、全部形码、English、symbol）

完整使用说明见 [docs/usage.md](docs/usage.md)；后续阶段见 [docs/architecture.md](docs/architecture.md)。

## 分发目录（dist/）

```
dist/
  yzime-app.exe          输入法主程序（必需）
  Data/                  词典与配置（必需，首次运行前请保持与 exe 同目录）
  tools/
    yzdict.exe           可选：基础词典维护（dump/info/build）
    yzime-cli.exe        可选：命令行查询、基准与词库管理（words 子命令）
```

`yzdict` 与 `yzime-cli` 不是运行输入法所必需，仅在用户需要直接修改 `.yzd` 基础词典或命令行批量管理词库时使用；
普通加词/改词/删词直接用「词库管理…」写入 `Data/user.yzu` 即可。

## 目录

| 目录 | 内容 |
|---|---|
| `crates/yzime-dict` | 词典格式、构建工具 `yzdict`、mmap 读取与索引 |
| `crates/yzime-core` | 拼音/双拼解析、模糊音、候选引擎 |
| `crates/yzime-cli` | 命令行查询/基准/词库管理（`words` 子命令）工具 |
| `crates/yzime-app` | Win32 输入法主程序 |
| `docs/` | 架构设计与影子兼容性说明 |
| `data/` | 本地词库与生成的 `.yzd`（不提交） |

## 快速开始

```bash
# 1. 构建
cargo build --release

# 2. 从影子 24.01.23 Data 目录导出全量词表（pinyin/形码/English/symbol 等）
python tools/export_shadow.py "<影子输入法解压目录>/Data" Data
target/release/yzdict.exe build Data/pinyin.tsv data/pinyin.yzd

# 3. 命令行验证
target/release/yzime-cli.exe --dict data/pinyin.yzd --query zhongguo
target/release/yzime-cli.exe --dict data/pinyin.yzd --query zg
target/release/yzime-cli.exe --dict Data/English.yzd --english --query rust

# 4. 运行输入法（需把 Data/pinyin.yzd 放到 exe 同目录的 Data 下）
target/release/yzime-app.exe
```

### 可选：导出影子扩展表与构建五笔词典

```bash
# 导出 pinyin/wubi98/wubi86/xiaohe/zhengma/cangjie/xinshiji/xingyi/xiandaiwubi/wubihua/English 等 TSV
# 以及 customs.txt、symbol.txt，并复制 @fzm.txt、@s2t.txt、@notes.txt
python tools/export_shadow.py "<影子输入法解压目录>/Data" Data

# 构建词典（Inputscheme 取 wubi98/wubi86/zhengma/cangjie/... 或 pinyin/xhsp/ziranma/...）
target/release/yzdict.exe build Data/wubi98.tsv Data/wubi98.yzd
target/release/yzdict.exe build Data/English.tsv Data/English.yzd

# .yzd 为二进制 mmap 词典：先 dump 成 TSV 再编辑/重建
target/release/yzdict.exe dump Data/pinyin.yzd pinyin.tsv
target/release/yzdict.exe build pinyin.tsv Data/pinyin.yzd
target/release/yzdict.exe info Data/pinyin.yzd
```

### 可选：命令行管理用户词库（与图形界面共用同一套逻辑）

```bash
# 导入文本/TSV 到用户层（默认权重 5000，编码按拼音规范化）
target/release/yzime-cli.exe words --user Data/user.yzu import my-words.tsv

# 从影子 ciku.db 导入指定表（如 wubi98 / pinyin），只保留权重 ≥ 20 的条目
target/release/yzime-cli.exe words --user Data/user.yzu import-db "D:/.../Data/ciku.db" wubi98 --min-weight 20

# 整理用户层（清理低权重/无效/重复）、查看、删除、导出
target/release/yzime-cli.exe words --user Data/user.yzu organize --min-weight 100
target/release/yzime-cli.exe words --user Data/user.yzu list --key zhong --limit 20
target/release/yzime-cli.exe words --user Data/user.yzu remove "zhong'guo" 中国
target/release/yzime-cli.exe words --user Data/user.yzu export user-export.tsv
```

> 写入前会自动备份原 `user.yzu` 为 `user.yzu.bak`，再以临时文件 + rename 原子替换；`--dry-run` 只统计不写盘。
> 导入/整理后输入法会自动热重载用户层，无需重启。

## 运行与热键

- 默认中文模式；`LShift` 单击切换中英；`CapsLock` 开启时字母直通。
- `Space` 首选上屏，`Enter` 原始编码上屏，`Esc` 清空，`1-9/0` 选词，`↑/↓` 移动选中，`PgUp/PgDn` 或 `-`/`=` 翻页。
- `'` 进入/退出临时英文模式（英文词库前缀补全，英文标点）；`←/→`、`Ctrl+A-Z` 编码回改；
  `Ctrl+=` 快捷造词；输入中 `Ctrl+0-9` 置顶候选、`Ctrl+Alt+0-9` 删除候选。
- 中文标点：`,` `。` 等常用标点自动全角；可在 `Data/@punct.txt` 自定义（每行 `ASCII<TAB>输出文本`）。
- `Ctrl+Alt+F12` 启用/禁用输入法；`Ctrl+Alt+Shift+Q` 退出。
- 状态提示与操作入口：
  - 桌面右下角有**悬浮状态图标**（绿=中文、蓝=英文、灰=停用），左键点击切换中/英，右键菜单可切换中英、启用/停用、打开「设置…」、退出；按住可拖动位置。
  - 系统托盘也有同款状态图标（Windows 11 若被折叠在 `^` 内，可拖到任务栏常显），交互与悬浮图标一致。
  - 启动时会弹出一次气泡提示；悬浮/托盘图标均为 `WS_EX_NOACTIVATE`，点击不会抢走当前输入框焦点。
- 配置读写 `Data/Yzime.ini`（`Inputscheme` 支持 9 种双拼/全拼 + 9 种形码，`ListNum`、`mhy`、`TextFont`、`FontSize`、配色、`FourCodeCommit`、`ZGuidePinyin` 等）。
  - 悬浮/托盘右键「设置…」打开常用设置面板，保存时就地写回 `Yzime.ini`（保留其它段落、键与注释），并热重载：
    字号/字体/配色重建候选窗，方案切换重新加载词典（保留用户层），简繁/辅助码/模糊音/各调频开关立即生效，状态图标按 `ShowFloat`/`ShowTray` 显隐。
  - `ShowFloat=1` / `ShowTray=1`（`[Settings]`，默认开启）控制悬浮状态图标与托盘图标是否显示。
  - 设置面板底部「词库管理…」打开用户词库窗口：通配查找、新建/编辑（双击可编辑）、撤销最近 10 次、
    导入文本/TSV、从影子 `ciku.db` 导入（可选表与最低权重）、整理、导出文本、删除选中、清空（二次确认）；操作结果即时显示并热重载。
- 自学习/调频配置（`[Settings]`）：`Learning`（默认 1）、`Wordfrequency`（默认 0）、`decfre`、`fixedword`、`Tofirst`。
- 其它配置（`[Settings]`）：`Traditional=1` 开启简繁转换；`fuzhuma=1` 开启辅助码（输入 `拼音\码`）；
  `Inputscheme=pinyin|xhsp|wubi98|wubi86` 切换方案。
- 自定义短语与符号：`Data/customs.txt` 每行 `key\tvalue`；`Data/symbol.txt` 每行 `key\tvalue\tcomment`（可用 `tools/export_shadow.py` 导出）；
  中文模式下输入 `\` + 分类码（如 `\jt`、`\fh`）显示符号，`Space`/数字选择。
- 自动化测试可设环境变量 `YZIME_TEST_INJECTED=1` 让钩子接受注入按键（正常使用不要设置）。

## M1 验证结果

- 真实词库（24.01.23 `ciku.db` 全量 pinyin，去重后 2,203,402 条）转换后 `pinyin.yzd` 约 105MB，mmap 打开 0.65ms；
  `English.yzd` 111,355 词（3.6MB）；其余 9 个形码词典合计约 18MB。
- 查询延迟（release，含候选去重/组装）：平均约 0.5ms/次（3000 次基准）。
- 端到端（Notepad）：`nihao `→你好、`zhongguo `→中国、`zg `→这个、`shijie`+`2`→时节，全部正确上屏。

## 许可

本项目采用 [MIT + No Capture License (MITNC-1.1)](https://github.com/the-shop/mitnc)：
在 MIT 宽松许可的基础上，限制对公开成果实施非对称研究封锁或 VIP 门槛化的 AI 实验室及其关联方使用
（`NC` 指 No Capture，并非“非商业”，个人与普通公司仍可自由使用、修改、分发和商用）。
该许可属于源码可用（source-available），不是 OSI 开源许可，GitHub/Gitee 等平台不会将其识别为标准许可证。

本项目为独立重写实现，不复制影子输入法（AutoHotkey 版）的源代码，仅兼容其公开的数据格式。
影子输入法原始作品的版权归原作者所有。
