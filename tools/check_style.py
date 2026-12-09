"""Проверка текстовых файлов AFMN на маркеры машинного текста.

Правила: без длинного тире, типографских кавычек и апострофов, неразрывных и
невидимых пробелов, управляющих символов; LF, UTF-8 без BOM, перевод строки в
конце файла.

Исключения: LICENSE, NOTICE, COPYING, LICENSE-*, каталог LICENSES (дословные
юридические тексты), а также .git, target, node2, .publish, backup.

Примеры:
    py314 tools/check_style.py
    py314 tools/check_style.py docs spec README.md
"""
from __future__ import annotations

import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

SKIP_DIRS = {".git", "target", "node2", ".node2", ".publish", "backup", ".monitor", ".office-verify"}
SKIP_FILES = {"LICENSE", "NOTICE", "COPYING"}

FORBIDDEN = {
    0x2014: "длинное тире",
    0x2013: "среднее тире",
    0x2018: "типографский апостроф",
    0x2019: "типографский апостроф",
    0x201C: "типографская кавычка",
    0x201D: "типографская кавычка",
    0x201E: "типографская кавычка",
    0x00AB: "кавычка-ёлочка",
    0x00BB: "кавычка-ёлочка",
    0x00A0: "неразрывный пробел",
    0x202F: "узкий неразрывный пробел",
    0x2009: "тонкий пробел",
    0x2011: "неразрывный дефис",
    0x200B: "нулевой ширины",
    0x200C: "нулевой ширины",
    0x200D: "нулевой ширины",
    0x2060: "невидимый разделитель",
    0x00AD: "мягкий перенос",
    0x2028: "разделитель строк",
    0x2029: "разделитель абзацев",
    0xFEFF: "BOM внутри текста",
}
for code in range(0x2000, 0x200B):
    FORBIDDEN.setdefault(code, "пробел вне ASCII")

TEXT_SUFFIXES = {".md", ".txt", ".json", ".toml", ".yml", ".yaml", ".rs", ".py",
                 ".ps1", ".sh", ".cfg", ".ini", ".html", ".css", ".js"}


def skipped(path: Path) -> bool:
    if path.name in SKIP_FILES or path.name.startswith("LICENSE-"):
        return True
    parts = set(path.relative_to(ROOT).parts)
    if "LICENSES" in parts:
        return True
    return bool(parts & SKIP_DIRS)


def check_file(path: Path) -> list[str]:
    problems = []
    raw = path.read_bytes()
    if raw.startswith(b"\xef\xbb\xbf"):
        problems.append("BOM в начале файла")
        raw = raw[3:]
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        return [f"не UTF-8: {error}"]
    if "\r" in text:
        problems.append("CRLF или CR в переводе строк")
    if not text.endswith("\n"):
        problems.append("нет перевода строки в конце")
    for number, line in enumerate(text.split("\n"), start=1):
        for column, char in enumerate(line, start=1):
            code = ord(char)
            if code in FORBIDDEN:
                problems.append(f"{number}:{column} U+{code:04X} {FORBIDDEN[code]}")
            elif code < 0x20 and code not in (0x09,):
                problems.append(f"{number}:{column} U+{code:04X} управляющий символ")
    return problems


def main() -> int:
    targets = [Path(arg) for arg in sys.argv[1:]] or [ROOT]
    files: list[Path] = []
    for target in targets:
        target = target.resolve()
        if target.is_file():
            files.append(target)
        elif target.is_dir():
            files.extend(path for path in target.rglob("*")
                         if path.is_file() and path.suffix.lower() in TEXT_SUFFIXES)
        else:
            print(f"нет пути: {target}")
            return 2

    checked = 0
    bad = 0
    for path in sorted(set(files)):
        try:
            relative = path.relative_to(ROOT)
        except ValueError:
            relative = path
        if skipped(path):
            continue
        checked += 1
        problems = check_file(path)
        if problems:
            bad += 1
            print(f"{relative}:")
            for problem in problems[:20]:
                print(f"  {problem}")
            if len(problems) > 20:
                print(f"  ... ещё {len(problems) - 20}")

    print(f"проверено файлов: {checked}, с нарушениями: {bad}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
