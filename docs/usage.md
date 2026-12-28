# 影子输入法原生版使用说明

本文面向普通使用者，介绍安装运行、日常输入、设置与外观调整、词库管理及常见问题。
开发/架构说明见 [architecture.md](architecture.md)，与影子原版数据格式的兼容细节见 [shadow-compat.md](shadow-compat.md)。

## 1. 安装与运行

当前为**绿色便携版**：单个 `yzime-app.exe` + 同目录 `Data/` 文件夹，不写注册表、不注册系统输入法，
解压即可使用，删除目录即卸载。

```
yzime-app.exe
Data/
  pinyin.yzd      内置全拼/小鹤词典
  wubi98.yzd      内置五笔 98 词典（可选）
  wubi86.yzd      内置五笔 86 词典（可选）
  Yzime.ini       配置文件（首次保存设置时自动补齐缺失键）
  user.yzu        用户词库（自学习、调频、导入的词都在这里）
  user.yzu.bak    上一次写盘前的用户词库自动备份
  @s2t.txt        简繁转换表（开启简繁时读取）
  @fzm.txt        辅助码表（开启辅助码时读取）
  customs.txt     自定义短语
  symbol.txt      符号命令表
```

1. 把 `yzime-app.exe` 与 `Data/` 放在同一目录；
2. 双击 `yzime-app.exe` 启动（无主窗口，右下角出现悬浮状态图标与托盘图标）；
3. 任意输入框中即可打字。退出：右键悬浮/托盘图标选「退出」，或按 `Ctrl+Alt+Shift+Q`。

> 首次启动会弹出一次气泡提示。程序为 64 位，仅依赖系统自带 DLL。

## 2. 状态图标与热键

| 操作 | 说明 |
|---|---|
| 悬浮图标 | 桌面右下角状态图标：绿=中文、蓝=英文、灰=停用；左键切换中/英，右键打开菜单，按住可拖动 |
| 托盘图标 | 系统托盘同款图标（Win11 可能折叠在 `^` 内，可拖到任务栏常显），交互与悬浮图标一致 |
| 右键菜单 | 切换中/英、启用/停用、设置…、词库管理…（设置面板内）、退出 |
| `LShift` 单击 | 切换中文/英文模式 |
| `CapsLock` | 大写锁定期间字母直通，不进入输入法 |
| `Ctrl+Alt+F12` | 启用/禁用输入法 |
| `Ctrl+Alt+Shift+Q` | 退出 |

## 3. 输入与候选键位

| 按键 | 作用 |
|---|---|
| `Space` | 首选上屏（候选为空时上屏原始输入） |
| `Enter` | 原始编码直接上屏 |
| `1`-`9` / `0` | 选择对应候选 |
| `↑` / `↓` | 移动选中项 |
| `PgUp` / `PgDn` 或 `-` / `=` | 翻页 |
| `Esc` | 清空当前输入并隐藏候选窗 |
| `Backspace` | 删除最后一个字符；刚自学习组词后 5 秒内按可撤销刚学的词 |

- 支持方案：全拼、小鹤双拼、五笔 98、五笔 86（在设置面板切换）。
- 简拼：如 `zg` → 这个/中国；模糊音、辅助码（`拼音\辅助码`，如 `zhongguo\ak` → 中国）、简繁转换均为开关项。
- 中文标点：`,` `.` 等常用标点自动全角；输入 `\` + 分类码（如 `\jt`、`\fh`）出符号候选。
- **中英混输**：中文模式下直接输入无法按拼音解析的英文（如 `rust`、`test`），候选窗不会消失，
  会显示 `1.rust` 这样的原始输入候选，按 `Space`/`Enter`/`1` 即可原样上屏；退格可继续编辑。
  这是内置的原始输入回退（`Raw`），**不需要额外安装英文词库**。
- 自学习：连续选词（≥2 个）且总词长 <9 时自动记住新词；动态调频需在设置中开启 `Wordfrequency`。

## 4. 设置面板

右键悬浮/托盘图标 →「设置…」。修改后点「保存」立即生效（无需重启），并就地写回 `Data/Yzime.ini`
（保留其它段落、键与注释）；「取消」放弃修改。面板底部还有「外观…」与「词库管理…」两个入口。

| 设置项 | 对应 `Yzime.ini` | 说明 |
|---|---|---|
| 输入方案 | `[Settings] Inputscheme` | `pinyin` 全拼 / `xhsp` 小鹤双拼 / `wubi98` / `wubi86` |
| 候选字体 / 字号 | `[GuiStyle] TextFont` / `FontSize` | 字号 10-48 |
| 每页候选数 | `[GuiStyle] ListNum` | 1-9 |
| 简繁转换 | `Traditional` | 需要 `Data/@s2t.txt` |
| 辅助码 | `fuzhuma` | 需要 `Data/@fzm.txt` |
| 模糊音 | `mhy` | 常用模糊音组 |
| 自学习（组词记忆） | `Learning` | 默认开 |
| 动态调频 | `Wordfrequency` | 默认关 |
| 重码降频 / 字频固定 / 一次到顶 | `decfre` / `fixedword` / `Tofirst` | 动态调频的子开关 |
| 显示悬浮状态图标 | `ShowFloat` | 默认开 |
| 显示系统托盘图标 | `ShowTray` | 默认开 |

> 方案/词典切换会先校验新词典能否打开，失败则提示且不改动当前配置；切换后保留用户词库 `user.yzu`。

## 5. 外观 / 皮肤

设置面板点「外观…」打开外观窗口，可调整候选框留白、边框宽度与配色，保存后立即重建候选窗并写回 `Yzime.ini`。
所有尺寸为**逻辑像素**，会按系统 DPI 自动缩放；默认值即当前外观。

| 界面项 | `[GuiStyle]` 键 | 默认 | 范围 | 作用 |
|---|---|---|---|---|
| 水平内边距 | `PadX` | 18 | 0-60 | 候选窗左右外边距 |
| 垂直内边距 | `PadY` | 14 | 0-60 | 候选窗上下外边距 |
| 候选间距 | `Gap` | 18 | 0-60 | 相邻候选之间的水平间距 |
| 高亮内边距 | `ItemPadX` | 5 | 0-30 | 选中高亮块相对文字的左右内边距 |
| 行内留白 | `RowPadY` | 8 | 0-40 | 每行文字上下留白（行高 = 字体行高 + 此值） |
| 行间距 | `RowGap` | 8 | 0-40 | 编码行与候选行之间的间距 |
| 边框宽度 | `BorderWidth` | 1 | 0-6 | 候选窗边框粗细，0 为无边框 |
| 背景色 | `BackgroundColor` | 见 ini | 颜色选择器 | 候选窗底色 |
| 文字色 | `TextColor` | 见 ini | 颜色选择器 | 普通候选文字色 |
| 高亮背景色 | `FocusBackColor` | 见 ini | 颜色选择器 | 选中项底色 |
| 高亮文字色 | `FocusColor` | 见 ini | 颜色选择器 | 选中项文字色 |
| 编码颜色 | `CodeColor` | 见 ini | 颜色选择器 | 顶部编码提示文字色 |
| 边框颜色 | `BorderColor` | 见 ini | 颜色选择器 | 候选窗边框色 |

颜色在 ini 中为 `RRGGBB` 十六进制。觉得默认候选框偏大时，可参考一组紧凑值：
`PadX=12`、`PadY=10`、`Gap=14`、`RowPadY=4`、`RowGap=6`、`BorderWidth=1`。
外观窗口底部有对应提示，也可直接编辑 `Yzime.ini` 后重启。

## 6. 词库说明

### 6.1 内置词典从哪来

- 拼音基础词典 `pinyin.yzd` 由影子输入法**较新版本**的拼音词库文本构建：
  `D:/Downloads/影子输入法/拼音词库/最新的拼音词库【24.01.23】/pinyin_20250417191855.txt`（43,593,664 字节，2025-04-17）。
  不是取了旧的小文件（旧版 `官方的拼音词库/pinyin_2...txt` 约 49.8MB，未采用）。
- 构建时 `yzdict build` 按 `(编码, 词语)` **去重并保留最高权重**，再由有效行生成紧凑词典：
  去重后 **1,345,215 条**（其中简拼索引组 517,951），`pinyin.yzd` 约 63MB，mmap 毫秒级打开。
- 五笔词典 `wubi98.yzd` / `wubi86.yzd` 由影子 `ciku.db` 对应表或导出文本构建（可选，缺失时无法切换到该方案）。

### 6.2 导入别人的词库存到哪里

- 所有导入、整理、自学习、调频的结果都写入 **`Data/user.yzu`**（UTF-8 文本，每行 `key\tvalue\tweight`）。
- **不会修改** 内置的 `pinyin.yzd` / `wubi98.yzd` 等基础词典；查询时基础词典与用户层合并，用户层权重高者优先。
- 每次写盘前自动把原文件备份为 **`Data/user.yzu.bak`**，再用临时文件 + rename 原子替换；输入法自动热重载用户层，无需重启。
- 导入文本时编码会按当前方案自动规范化（如全拼 `ceshi` → `ce'shi`），重复 `(key, value)` 取高权重；
  基础词典已有且权重不低于导入值的条目会跳过，避免膨胀。

### 6.3 图形界面管理（设置面板 →「词库管理…」）

- 查看当前用户词库统计与条目列表（最多显示前 2000 条，可搜索）；
- 「导入文本」：支持 `key\tvalue[\tweight]` 或 `key=value[=weight]`，可设置默认权重；
- 「导入 ciku.db」：选择影子 `Data/ciku.db`，自动识别 `pinyin` / `wubi98` 等表，可设最低权重；
- 「整理」：按最低权重过滤、清理无效编码、合并重复；
- 「导出」：导出为 TSV 文本；
- 「删除选中」/「清空」：清空有二次确认。

### 6.4 命令行管理（与界面共用逻辑）

```bash
# 导入文本/TSV（默认权重 5000）
yzime-cli.exe words --user Data/user.yzu import my-words.tsv --default-weight 5000

# 从影子 ciku.db 导入指定表，只保留权重 >= 20
yzime-cli.exe words --user Data/user.yzu import-db "D:/.../Data/ciku.db" wubi98 --min-weight 20

# 整理 / 查看 / 删除 / 导出 / 统计
yzime-cli.exe words --user Data/user.yzu organize --min-weight 100
yzime-cli.exe words --user Data/user.yzu list --key zhong --limit 20
yzime-cli.exe words --user Data/user.yzu remove "zhong'guo" 中国
yzime-cli.exe words --user Data/user.yzu export user-export.tsv
yzime-cli.exe words --user Data/user.yzu stats
```

- 方案参数 `--scheme pinyin|xhsp|wubi`（默认 `pinyin`）；`--dry-run` 只统计不写盘。
- 命令行查询/基准：`yzime-cli.exe --dict Data/pinyin.yzd --query zhongguo`、`--bench`。
- 构建/查看词典：`yzdict.exe build <词库文本> Data/pinyin.yzd`、`yzdict.exe info Data/pinyin.yzd`。

### 6.5 替换内置词典

用 `yzdict build <新的影子词库文本> Data/pinyin.yzd` 重新生成并覆盖 `Data/pinyin.yzd` 后重启输入法即可；
`yzdict` 同时支持 `拼音\t汉字\t权重` 与 `拼音=汉字=权重` 两种行格式。

## 7. 常见问题

**Q1：中文模式下输入英文，输入到一半候选窗消失了？**
旧版本在拼音解析失败且无候选时会隐藏候选窗。现已加入原始输入回退：如 `rust` 会显示 `1.rust`，
`Space`/`Enter`/`1` 原样上屏，退格可继续编辑，不再“像崩了一样”。无需英文词库；若以后需要英文补全/释义，
可再导入英文词库到用户层或扩展词库，不是当前必需项。

**Q2：为什么候选框比别的输入法大？怎么调小？**
所有留白、间距、边框与 6 种配色都可在「设置… → 外观…」中调整并实时生效，也可直接改 `Yzime.ini` 的
`[GuiStyle]` 对应键（见第 5 节）。

**Q3：以后做 TSF 还能保持绿色便携版吗？**
TSF 文本服务是进程内 COM DLL，需要注册 CLSID/语言配置（可 HKCU 每用户注册免管理员），
无法做到当前这种“纯单 exe 解压即用、完全不写注册表”。可行方案是：单目录 + 一键注册/卸载脚本（免管理员、可整体拷走），
或提供安装器；同时保留当前绿色 exe 作为便携/回退模式。TSF DLL 还需区分 x64/x86。

**Q4：导入词库后为什么打 `ceshi` 不出现新词？**
词库 key 需要音节分隔。请通过图形界面或 `yzime-cli words import` 导入（会自动按当前方案把 `ceshi` 规范化为 `ce'shi`）；
手工编辑 `user.yzu` 时也要写 `ce'shi\t测试词\t5000`。

**Q5：设置或皮肤改坏了怎么恢复？**
直接编辑 `Data/Yzime.ini` 删除对应键（恢复默认值），或恢复 `Data/user.yzu.bak` 找回上一次用户词库；
内置词典 `pinyin.yzd` 不会被日常使用修改。

**Q6：自动化/脚本模拟按键不生效？**
输入法默认忽略注入按键。测试时可设环境变量 `YZIME_TEST_INJECTED=1` 后启动（正常使用不要设置）。
