# 影子输入法兼容性备忘

来源：`D:/Downloads/影子输入法/`（1.5.6 / 1.7.3 / 2.1.0 / 24.01.23）。

## 1. 词库 `Data/ciku.db`（SQLite）

- 表 `pinyin(jp TEXT, key TEXT, value TEXT, weight INTEGER)`，24.01.23 共 2,203,402 行，166.8MB。
- `key`：全拼编码，音节用 `'` 分隔，ü 写作 `v`（如 `lv`、`nv`），全小写，无空格。
- `jp`：每音节首字母用 `'` 连接（如 `zhong'guo` → `z'g`）；单音节 `zhong` → `z`。24.01.23 有 781,062 个不同 jp。
- `value`：字/词，UTF-8。
- `weight`：越大越靠前。
- 索引：只有 `sy_pinyin(jp)`，没有 `key` 索引（原版慢的原因之一）。
- 其它表：`wubi86`、`wubi98`、`xiaohe`、`五笔画`、`仓颉`、`形意检字法`、`新世纪`、`现代五笔`、`郑码`，结构同为 `(key, value, weight)`。
- 扩展库 `Data/ciku_extend.db`：`English(key,weight)`（111,355 词）、`customs`（0）、`hotstrings`（7）、`functions`（13）、`symbol`（4,581）。
- 词库源文本（24.01.23）：`拼音词库/最新的拼音词库【24.01.23】/pinyin_20250417191855.txt`，UTF-8-BOM，每行 `拼音\t汉字\t权重`，约 134.5 万行；
  实测它是 `ciku.db/pinyin`（220.3 万条）的**真子集**（文本独有 0 条），因此本项目直接以 `ciku.db` 全量表构建 `pinyin.yzd`。
- 权重类型：`ciku.db/pinyin` 有 161 条权重为小数（`吧`/`把`/`八`、`是`/`事`/`时`、`一`/`以`、`的`/`得`、`只能`/`智能`、`一起`/`以前` 等高频词），
  导出/构建/导入统一四舍五入取整，不能截断成 0；`wubi86`/`wubihua` 各有 1 条小数权重，其余形码表均为整数。
- 排序：完整编码精确匹配按权重降序；单音节/完整输入不混入更长前缀词；仅末尾未输完走前缀匹配；多音节完整输入在精确词后追加较短音节前缀词；
  简拼仅用于无法按拼音解析的输入（如 `zg`/`rm`）。

## 2. 其它数据文件

- `Data/@fzm.txt`：辅助码 `字=码`。
- `Data/@s2t.txt`：简繁映射。
- `Data/@wubi98.txt`：五笔编码。
- `Data/Yzime.ini`：配置（`[Settings] Inputscheme=pinyin|xhsp|...`、`ListNum`、`Learning`、`MemoryDB`、`CloudInput`、`Traditional` 等；`[GuiStyle]` 字体/颜色/皮肤；`[Hotkey] Switch=LShift`；`[DBFile]`）。
- `Data/yzskin/`：皮肤。
- 双拼方案表见原版 `Lib/suanfa_pinyin.ahk` 中 `xhspjm`（小鹤）、`zrmspjm`（自然码）、`wrspjm`（微软）、`sgspjm`（搜狗）、`abcspjm`、`jjspjm`、`dnspjm`（大牛）、`xyspjm`（小月）。

## 3. 原版输入行为要点（M1 对齐）

- 中文模式下字母/标点被热键吞掉，由脚本重组；`LShift` 切换中英；`CapsLock` 直通。
- 候选键：`1-9/0`；翻页：`[]`、`-=`、`PgUp/PgDn`；`Space` 首选；`Enter` 编码上屏；`Esc` 清空。
- 标点全角映射：`,`→`，`、`.`→`。`、`;`→`；`、`:`→`：`、`?`→`？`、`!`→`！` 等；可用 `@punct.txt` 覆盖。
- 英文：`'` 引导临时英文模式，按 `English` 表前缀匹配、精确优先、其余按词频排序，英文标点半角。
- 自定义短语备注：`000` 自动上屏、三位位置编号、`{}` 模拟按键；`{Func}`/`{Fast}` 等未实现。
- 多双拼/多形码、`z` 引导拼音、形码四码上屏已按原版 `suanfa_pinyin.ahk` 与配置项移植。
- 拼音候选来源：精确词 > 前缀词 > 简拼 > 单字；支持模糊音（`z/zh`、`c/ch`、`s/sh`、`n/l`、`an/ang`、`en/eng`、`in/ing`、`ian/iang`、`uan/uang`）。

## 4. 原版主要问题（重写时避免）

1. 主线程同步 SQLite 查询 + `REGEXP` 由 AHK 回调逐行执行 + `GetTable` 逐行回调。
2. 每次按键全量 GDI+ 重建字体/画刷/DIB 并重绘。
3. 单线程 AHK + `Critical` 长占用导致低级键盘钩子超时、按键丢失。
4. `GetCaretPos` 走 MSAA 跨进程调用，前台程序卡住时输入法一起卡。
5. 自学习/调频同步写盘、`MemoryDB` 整库保存、60s 空闲 `SetProcessWorkingSetSize`。
6. 默认开启云输入（HTTP 到百度/ggcloud）与自动更新。
7. 启动即创建两个 IE ActiveX 配置窗口；24.01.23 还打包 QuickZ 等大量外围代码。
