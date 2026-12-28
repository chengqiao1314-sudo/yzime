#!/usr/bin/env python3
"""从影子输入法 Data 目录导出词库/扩展表为 Yzime Native 可用的文本格式。

用法:
    python tools/export_shadow.py <影子Data目录> <输出目录>

导出内容（仅依赖 Python 标准库 sqlite3）:
    wubi98.tsv / wubi86.tsv  <- ciku.db 的 wubi98 / wubi86 表（key\tvalue\tweight）
    customs.txt              <- ciku_extend.db 的 customs 表（key\tvalue\tcomment）
    symbol.txt               <- ciku_extend.db 的 symbol 表（key\tvalue\tcomment）
    @fzm.txt / @s2t.txt      <- 原样复制（若存在）

之后可用 `yzdict build wubi98.tsv wubi98.yzd` 生成五笔词典。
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
            for row in cur:
                parts = ["" if v is None else str(v) for v in row]
                if not parts[0] or not parts[1]:
                    continue
                f.write("\t".join(parts) + "\n")
                n += 1
        print(f"导出 {table}: {n} 行 -> {out_path}")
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

    for table in ("wubi98", "wubi86"):
        export_table(
            main_db,
            table,
            os.path.join(out_dir, f"{table}.tsv"),
            ("key", "value", "weight"),
        )
    for table in ("customs", "symbol"):
        export_table(
            extend_db,
            table,
            os.path.join(out_dir, f"{table}.txt"),
            ("key", "value", "comment"),
        )
    for name in ("@fzm.txt", "@s2t.txt"):
        src = os.path.join(data_dir, name)
        if os.path.isfile(src):
            shutil.copyfile(src, os.path.join(out_dir, name))
            print(f"复制 {name} -> {out_dir}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
