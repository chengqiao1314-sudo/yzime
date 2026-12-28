# 架构设计（方案 C：原生重写）

## 1. 目标与非目标

目标：

- 绿色免安装：单 exe + `Data/` 目录，不写注册表、不装服务（TSF 作为后续可选增强模式）。
- 输入热路径原生实现，按键到候选上屏的目标延迟 < 10ms（P95），主线程零阻塞。
- 兼容影子输入法的词库、辅助码、简繁、配置、皮肤生态（渐进式）。
- 词库可扩展到 200 万条以上仍保持低延迟与低启动开销。

非目标（M1 不做）：

- 插件系统、魔法字符串/超级命令、云输入、自动更新、QuickZ/VIMD/KMCounter 等外围功能。
- TSF 文本服务（M3 可选增强模式）。
- 32 位版本。

## 2. 分层

```
┌──────────────────────────────────────────────────────────┐
│ yzime-app (Win32)                                        │
│  ├─ Hook 线程：WH_KEYBOARD_LL，只做过滤/投递，绝不阻塞      │
│  ├─ 输入线程：状态机（中英、编码、翻页、选择、上屏）         │
│  ├─ 引擎查询：内存 mmap 词典，无锁只读，<1ms               │
│  └─ UI 线程：分层候选窗（GDI，字体/画刷/DIB 复用，按需重绘） │
├──────────────────────────────────────────────────────────┤
│ yzime-core                                               │
│  ├─ 全拼/双拼解析、简拼、模糊音                            │
│  ├─ 候选装配与排序（精确 > 前缀 > 简拼 > 单字）             │
│  └─ 自学习/调频（M2，异步落盘）                            │
├──────────────────────────────────────────────────────────┤
│ yzime-dict                                               │
│  ├─ pinyin.yzd：mmap 只读紧凑词典                          │
│  ├─ key 索引（前缀范围） + jp 索引（按权重降序）            │
│  └─ yzdict 构建工具（txt / ciku.db → yzd）                │
└──────────────────────────────────────────────────────────┘
```

## 3. 性能约束（硬指标）

- 钩子回调（`WH_KEYBOARD_LL`）内只做 O(1) 判断和 `PostMessage`/通道发送，不做查询、不做 IO、不做渲染。
- 输入线程不做磁盘/网络/跨进程同步调用；词典全部 mmap 只读，查询为纯内存二分 + 有界扫描。
- 候选窗资源（字体、画刷、内存 DC）启动时创建一次并复用；只在候选/编码变化时重绘。
- 任何写盘（自学习、调频）走独立线程 + WAL + 批量提交，不阻塞输入。
- 启动不创建 WebView/浏览器控件；不自动联网。

## 4. 词典格式 `pinyin.yzd`（v1，小端）

条目 = `(key, value, weight)`，其中 `key` 为影子格式的全拼编码（音节用 `'` 分隔，ü 写作 `v`），
`jp` 为每音节首字母用 `'` 连接（构建时计算）。

区段（Header 96 字节）：

| 偏移 | 字段 | 说明 |
|---|---|---|
| 0 | magic `YZD1` | 4 字节 |
| 4 | version u32 | = 1 |
| 8 | entry_count u32 | 条目数 N |
| 12 | jp_count u32 | 不同 jp 数 |
| 16 | reserved u32 | 0 |
| 24 | keys_off u64 | `[u32; N+1]` key 偏移表 |
| 32 | key_blob_off u64 | key 字节区（按 key 升序，同 key 按 weight 降序） |
| 40 | vals_off u64 | `[u32; N+1]` value 偏移表 |
| 48 | val_blob_off u64 | value UTF-8 字节区 |
| 56 | weights_off u64 | `[u32; N]` 权重 |
| 64 | jp_off u64 | `[u32; jp_count+1]` jp 偏移表 |
| 72 | jp_blob_off u64 | jp 字节区（升序） |
| 80 | jp_idx_off u64 | `[u32; jp_count+1]` jp 条目索引偏移表 |
| 88 | jp_entries_off u64 | `[u32; M]` 条目下标（同 jp 内按 weight 降序） |

查询：

- 全拼/双拼/前缀：对 key 做二分定位 `[prefix, prefix_end)`，扫描该范围取权重最高的若干条。
- 简拼：对 jp 做二分，直接取该 jp 下前 N 条（已按权重排序）。
- 单字回退：在前缀范围中过滤 `value` 为单字符的条目。

## 5. 输入状态机（M1）

- 默认中文模式；`LShift` 单击切换中英；`CapsLock` 开启时字母直通。
- 字母：进入/追加编码；`Backspace` 删除；`Esc` 清空。
- `Space`：首选上屏；无候选时上屏原始编码。
- `Enter`：上屏原始编码。
- `1-9/0`：选择候选；`Up/Down` 移动选中；`PageUp/PageDown`、`-/=` 翻页。
- 标点：有编码时先上屏首选再输出标点；中文模式输出全角标点（`，。；：！？` 等）。
- 其它按键直通。
- `Ctrl+Alt+F12` 启用/禁用；`Ctrl+Alt+Shift+Q` 退出。

## 6. 里程碑

- **M1（当前）**：绿色模式核心（钩子、全拼/小鹤双拼、简拼、模糊音、候选窗、SendInput、yzd 词典、CLI）。
- **M2**：形码/五笔、辅助码 `@fzm`、简繁 `@s2t`、自定义短语/魔法字符串、自学习与调频（异步 WAL）、词库管理（导入/整理/导出，CLI + 界面）、皮肤。
- **M3**：TSF 文本服务（可选增强模式）、UIAccess、剪贴板回退、更好的兼容性矩阵（管理员窗口/Electron/终端/远程桌面）。
- **M4**：插件、超级命令、多方案切换 UI。

## 7. 技术选型

- 语言：Rust（1.95，`x86_64-pc-windows-msvc`），仅依赖 `windows-sys`（Win32 FFI），无其它第三方 crate。
- 构建：`cargo build --release`；产物为单 exe，静态 CRT（Rust MSVC 默认）。
- 词典读取：`CreateFileMapping`/`MapViewOfFile` 只读映射，按需分页，启动不读整库。

## 8. 用户层与自学习/调频（M2）

- 用户层文件 `Data/user.yzu`：UTF-8 文本，每行 `key\tvalue\tweight`，按 `(key, value)` 升序。
  既保存自学习新词，也保存调频后的权重覆盖（与基础词典同 `(key, value)` 时以用户层为准）。
- 查询合并：精确/前缀/简拼查询同时合并基础词典与用户层条目，按权重降序输出。
- 前缀分词：完整输入（≥3 音节）在精确候选之后追加音节边界前缀的较短词候选（`rest_letters > 0`），
  选中后保留剩余编码继续组词，用于连续选词与组词自学习。
- 自学习（`Learning=1`）：一次输入会话内连续选词 ≥2 个、总词长 <9、非 Esc/Enter/Backspace 结束时，
  若 `(key, value)` 不存在则插入用户层，权重 `max(5000, 同 jp 最大权重 + 1)`；
  学习后 5 秒内、非输入状态下按 `Backspace` 删除该词（按键本身仍透传）。
- 动态调频（`Wordfrequency=1`）：选中候选后提升权重
  `weight + 1 + (top - weight) / denom`（`rank<5` 时 `denom=max(rank-1,1)`，否则 `(2*rank-6)/(rank-4)`）；
  `Tofirst` 直接置顶为 `top+1`；`fixedword` 单字不调频；`decfre` 选中多字词时同编码其他词权重 -5。
- 落盘：主线程只改内存并置脏标记；`WM_TIMER`（1 秒）序列化快照交给后台线程，
  写临时文件后 `rename` 原子替换；退出前同步落盘一次。

## 9. 扩展数据与方案（M2）

| 数据文件（Data 目录） | 格式 | 作用 |
|---|---|---|
| `@s2t.txt` | `简=繁[ 备选...]` | 简繁转换（`Traditional=1` 时输出按最长匹配转换） |
| `@fzm.txt` | `字=码` | 辅助码（`fuzhuma=1`）；单字取全码，2~4 字取每字首码 |
| `customs.txt` | `key\tvalue[\tcomment]` | 自定义短语，输入精确匹配时置顶显示 |
| `symbol.txt` | `key\tvalue\tcomment` | 符号表，`\` + 分类码查询（同 key 按 comment 数字降序） |
| `wubi98.yzd` / `wubi86.yzd` | YZD1 词典 | 五笔方案词典（`Inputscheme=wubi98|wubi86`） |

- 辅助码输入：`拼音\辅助码`（如 `zhongguo\ak`）；多字词按辅助码子序列匹配，单字按前缀匹配；无匹配时回退为不过滤。
  输入含 `\` 时单次选词也触发自学习判定（对应影子 `Learnfg+InStr(input,"\")>1`）。
- 符号/命令：中文模式下 `\` + 字母进入符号查询，候选来源 `Symbol`，选中后直接上屏，不参与调频/自学习。
- 原始输入回退：查询结果为空且输入非空时（如英文 `rust` 无法按拼音解析），引擎追加一个 `Raw` 候选
  （`value`/`key` 为规范化输入，权重 0），保证候选窗不消失；选中 `Raw` 时直接上屏，不参与调频/自学习。
  符号命令（`\zzz` 无匹配）不回退，保持原有行为。
- 五笔/形码：`Scheme::Wubi` 直接按编码查词典（精确优先，再补编码前缀），不做拼音解析与模糊音。
- 导出工具 `tools/export_shadow.py` 从影子 `ciku.db`/`ciku_extend.db` 导出 `wubi98.tsv`、`wubi86.tsv`、
  `customs.txt`、`symbol.txt`，并复制 `@fzm.txt`、`@s2t.txt`。

## 10. 状态图标与候选窗布局

- 托盘图标（`tray.rs`，`Shell_NotifyIconW`）与悬浮状态图标（`float.rs`，置顶 `WS_EX_NOACTIVATE` 小窗）
  共用同一状态：绿「中」/ 蓝「英」/ 灰「停」。左键切换中英，右键弹出菜单（中文/英文/启用停用/退出）；
  悬浮图标支持按住拖动。钩子回调中只置 `tray_dirty` 标记并 `PostMessage` 唤醒主循环，图标更新在主线程完成。
- 候选窗行高取 `GetTextMetricsW` 的 `tmHeight + tmExternalLeading`（而非仅由字号换算的字符高度），
  拼音行、候选行与高亮背景均按实际行高布局，避免大字号（如 `FontSize=20`）时底部被截断。
  候选窗的外边距、候选间距、高亮内边距、行内留白、行间距与边框宽度均来自 `Config` 的皮肤字段
  （默认 `PadX=18`/`PadY=14`/`Gap=18`/`ItemPadX=5`/`RowGap=8`/`RowPadY=8`/`BorderWidth=1` 逻辑像素），
  按 DPI 缩放，可在「设置… → 外观…」中调整。

## 11. 常用设置面板与热重载

- 入口：悬浮状态图标 / 托盘图标右键菜单「设置…」。
- 实现（`settings.rs`）：原生 Win32 控件窗口（`COMBOBOX` 方案、`EDIT` 字体/字号/候选数、`BUTTON` 复选开关、保存/取消/外观/词库管理）。
  焦点在设置窗口内时键盘钩子直接放行按键，避免编辑字体名等输入被截获；打开设置前结束当前输入会话并隐藏候选窗。
- 外观/皮肤窗口（`skin.rs`，设置面板「外观…」）：布局 Edit（`PadX`/`PadY`/`Gap`/`ItemPadX`/`RowPadY`/`RowGap`/`BorderWidth`）
  与 6 个颜色按钮（`ChooseColorW`，背景/文字/高亮背景/高亮文字/编码/边框），保存后经 `apply_config` 写回 `[GuiStyle]` 并重建候选窗；
  焦点在皮肤窗口内时钩子同样放行按键。
- 可调项：输入方案（全拼/小鹤双拼/五笔 98/五笔 86）、候选字体、候选字号（10–48）、每页候选数（1–9）、
  简繁转换、辅助码、模糊音、自学习、动态调频、重码词降频、字频固定、一次到顶、显示悬浮图标、显示托盘图标。
- 保存（`Config::save_to`）：读取现有 `Data/Yzime.ini`，保留其它段落、键与注释，就地更新本程序管理的键
  （`[Settings]`：`Inputscheme`/`Traditional`/`fuzhuma`/`mhy`/`Learning`/`Wordfrequency`/`decfre`/`fixedword`/`Tofirst`/`ShowFloat`/`ShowTray`；
  `[GuiStyle]`：`FontSize`/`ListNum`/`TextFont`/`BackgroundColor`/`TextColor`/`FocusBackColor`/`FocusColor`/`CodeColor`/`BorderColor`/`PadX`/`PadY`/`Gap`/`ItemPadX`/`RowGap`/`RowPadY`/`BorderWidth`），
  缺失的键补写到对应段落末尾，保留 BOM 与换行风格；颜色写为 `RRGGBB` 十六进制。
- 热重载（`apply_settings` / `apply_config`）：`apply_settings` 仅把表单映射为完整 `Config` 后交给 `apply_config`，皮肤窗口也复用 `apply_config`：
  - 方案/词典变化：先 `Dict::open` 校验新词典，失败则弹提示且不保存；成功后 `Engine::replace_dict` 切换（保留用户层）。
  - 模糊音：`Engine::set_fuzzy`；辅助码：`Engine::set_fzm`（按 `fuzhuma` 加载或清空 `@fzm.txt`）；简繁：按 `Traditional` 加载或清空 `@s2t.txt`。
  - 字体/字号/配色/皮肤布局变化：`CandView::recreate` 重建候选窗与字体/画刷。
  - `ShowFloat`/`ShowTray`：动态创建或销毁悬浮窗/托盘图标，状态颜色沿用当前中/英/停用状态。

## 12. 词库导入与整理

- 核心逻辑（`yzime-core/vocab.rs`）：
  - 文本解析：每行 `key\tvalue[\tweight]` 或 `key=value[=weight]`，忽略空行与 `#`/`;` 注释；
    缺少权重用默认权重（默认 5000），同一 `(key, value)` 保留较高权重。
  - 编码规范化（`normalize_key`）：按当前方案把编码转为词库 key——全拼 `ceshi` → `ce'shi`，小鹤双拼转全拼 key，五笔保持原样；
    无法解析的编码保持原样。
  - 合并（`merge_entries`）：同一 `(key, value)` 保留较高权重；用户层已存在且权重更高则未变；
    基础词典已有且权重不低于导入值则跳过（避免把基础词库重复写入用户层）。
  - 整理（`organize_user`）：规范化 key/value、清理无效条目、按最低权重过滤、合并重复（保留高权重）。
  - 备份与落盘：`backup_user_file` 写盘前复制为 `user.yzu.bak`；`save_user_with_backup` 备份后由 `UserDb::save_sync`
    以临时文件 + rename 原子替换。
- 影子 `ciku.db` 只读解析（`yzime-dict/sqlite.rs`，纯标准库实现，无第三方依赖）：
  - 解析 SQLite 3 文件头、表 B-Tree（叶页 0x0D / 内部页 0x05）、记录格式（varint/序列类型/溢出页）与 `sqlite_master`；
  - 从 `CREATE TABLE` 语句解析列名，按 `key` / `value` / `weight` 列提取条目（`pinyin` 表忽略 `jp` 列）；
  - `pick_table` 按偏好（当前方案 → `pinyin` → `wubi98` → `wubi86` → 第一个表）自动选表；
  - 支持 UTF-8 / UTF-16LE / UTF-16BE 文本编码。
- 入口：
  - CLI：`yzime-cli words --user <user.yzu> <import|import-db|organize|list|remove|export|stats>`，
    支持 `--scheme pinyin|xhsp|wubi`、`--default-weight`、`--min-weight`、`--dry-run`、`--key`、`--limit`。
  - 图形界面（`lexicon.rs`）：设置面板「词库管理…」打开；显示用户层路径与条数、列表（最多前 2000 条）、
    按钮：导入文本/TSV、从 ciku.db 导入（表可选自动/pinyin/wubi98/wubi86/xiaohe）、整理、导出文本、删除选中、清空词库；
    文件选择使用系统 `GetOpenFileNameW`/`GetSaveFileNameW`；焦点在词库窗口内时钩子放行按键。
  - 应用内热重载（`main.rs` 的 `commit_user` / `lexicon_*`）：在用户层副本上执行修改 → 先同步落盘当前状态 → 备份 →
    原子写入新状态（`AsyncSaver::save_and_wait` 等待写盘完成）→ `Engine::replace_user` 替换用户层并清空当前输入会话。
