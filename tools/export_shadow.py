#!/usr/bin/env python3
"""从影子输入法 Data 目录导出词库/扩展表为 Yzime Native 可用的文本格式。

用法:
    python tools/export_shadow.py <影子Data目录> <输出目录>

导出内容（仅依赖 Python 标准库 sqlite3）:
    pinyin.tsv               <- ciku.db 的 pinyin 表全量（key\tvalue\tweight）
    wubi98.tsv / wubi86.tsv  <- ciku.db 的 wubi98 / wubi86 表
    xiaohe.tsv / zhengma.tsv / cangjie.tsv / xinshiji.tsv /
    xingyi.tsv / xiandaiwubi.tsv / wubihua.tsv <- ciku.db 其它形码表
    English.tsv              <- ciku_extend.db 的 English 表（word\tword\tweight）
    customs.txt / symbol.txt <- ciku_extend.db 的 customs / symbol 表
    @fzm.txt / @s2t.txt      <- 原样复制（若存在）

之后可用 `yzdict build <表>.tsv <表>.yzd` 生成词典。
"""

import os
import shutil
import sqlite3
import sys


def export_table(db_path, table, out_path, columns):
    if not os.path.isfile(db_path):
        print(f"跳过 {table}: 未找到 {db_path}")
        return 0
    con = sqlite3.connect(db_path)
    try:
        cur = con.cursor()
        cur.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name=?",
            (table,),
        )
        if not cur.fetchone():
            print(f"跳过 {table}: 表中不存在")
            return 0
        cols = ", ".join(columns)
        cur.execute(f"SELECT {cols} FROM '{table}'")
        n = 0
        with open(out_path, "w", encoding="utf-8", newline="\n") as f:
            is_weight = columns == ("key", "value", "weight")
            for row in cur:
                parts = ["" if v is None else str(v) for v in row]
                if not parts[0] or not parts[1]:
                    continue
                if is_weight and len(parts) >= 3:
                    # 影子部分词频为小数（如 365292.835），统一四舍五入为整数
                    try:
                        parts[2] = str(max(0, int(round(float(parts[2])))))
                    except ValueError:
                        parts[2] = "0"
                f.write("\t".join(parts) + "\n")
                n += 1
        print(f"导出 {table}: {n} 行 -> {out_path}")
        return n
    finally:
        con.close()


def export_english(db_path, out_path):
    if not os.path.isfile(db_path):
        print(f"跳过 English: 未找到 {db_path}")
        return 0
    con = sqlite3.connect(db_path)
    try:
        cur = con.cursor()
        cur.execute(
            "SELECT name FROM sqlite_master WHERE type='table' AND name='English'"
        )
        if not cur.fetchone():
            print("跳过 English: 表中不存在")
            return 0
        n = 0
        with open(out_path, "w", encoding="utf-8", newline="\n") as f:
            for key, weight in cur.execute("SELECT key, weight FROM English"):
                word = "" if key is None else str(key).strip().lower()
                if not word or not word.isascii() or not word.isalpha():
                    continue
                f.write(f"{word}\t{word}\t{max(0, int(round(float(weight or 0))))}\n")
                n += 1
        print(f"导出 English: {n} 行 -> {out_path}")
        return n
    finally:
        con.close()


def main():
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    data_dir, out_dir = sys.argv[1], sys.argv[2]
    os.makedirs(out_dir, exist_ok=True)

    main_db = os.path.join(data_dir, "ciku.db")
    extend_db = os.path.join(data_dir, "ciku_extend.db")

    main_tables = (
        ("pinyin", "pinyin"),
        ("wubi98", "wubi98"),
        ("wubi86", "wubi86"),
        ("xiaohe", "xiaohe"),
        ("郑码", "zhengma"),
        ("仓颉", "cangjie"),
        ("新世纪", "xinshiji"),
        ("形意检字法", "xingyi"),
        ("现代五笔", "xiandaiwubi"),
        ("五笔画", "wubihua"),
    )
    for table, name in main_tables:
        export_table(
            main_db,
            table,
            os.path.join(out_dir, f"{name}.tsv"),
            ("key", "value", "weight"),
        )
    # 英语词库：English 表只有 key/weight 两列，value 取 key
    export_english(extend_db, os.path.join(out_dir, "English.tsv"))
    for table in ("customs", "symbol"):
        export_table(
            extend_db,
            table,
            os.path.join(out_dir, f"{table}.txt"),
            ("key", "value", "comment"),
        )
    for name in ("@fzm.txt", "@s2t.txt", "@notes.txt"):
        src = os.path.join(data_dir, name)
        if os.path.isfile(src):
            shutil.copyfile(src, os.path.join(out_dir, name))
            print(f"复制 {name} -> {out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
