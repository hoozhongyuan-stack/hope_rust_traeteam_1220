#!/usr/bin/env python3
"""B0 文档基线检查（仅依赖 Python 标准库）。

检查项：
1. docs/requirements/ 下 13 份 V1.0 文档齐全，且与 SHA256SUMS.txt 校验和一致；
2. 治理文档齐全（PROJECT、PROGRESS、追踪矩阵、契约清单、AGENTS、CI）；
3. docs/PROGRESS.md 含规定列且状态取值合法；
4. 追踪矩阵覆盖 16 个模块，契约清单覆盖 CT-01~CT-16 与 CT-B01~CT-B04；
5. 上述文档中的本地 Markdown 链接目标存在（外链与纯锚点跳过）。
"""

from __future__ import annotations

import hashlib
import re
import sys
from pathlib import Path
from urllib.parse import unquote

ROOT = Path(__file__).resolve().parents[2]
REQ_DIR = ROOT / "docs" / "requirements"
SUMS = REQ_DIR / "SHA256SUMS.txt"

REQUIRED_REQ_DOCS = [
    "01-官网管理与CRM客户管理-正式需求-V1.0.md",
    "02-合同项目工单与财务对账-正式需求-V1.0.md",
    "03-产品资产销售提成组织权限与审批-正式需求-V1.0.md",
    "04-知识库智能体工作台报表系统设置与私有化部署-正式需求-V1.0.md",
    "技术栈方案-V1.0.md",
    "跨模块业务一致性检查报告-V1.0.md",
    "数据库详细设计-V1.0.md",
    "系统需求规格说明书 V1.0.md",
    "系统页面及交互详细设计-V1.0.md",
    "系统总体技术架构设计-V1.0.md",
    "系统UI视觉设计规范-V1.0.md",
    "专项操作权限与状态机矩阵-V1.0.md",
    "API接口详细设计-V1.0.md",
]

REQUIRED_DOCS = [
    "docs/PROJECT.md",
    "docs/PROGRESS.md",
    "docs/traceability/需求追踪矩阵.md",
    "docs/contracts/跨模块衔接规则-契约测试清单.md",
    "AGENTS.md",
    ".github/workflows/ci.yml",
    "scripts/ci/check_docs.py",
]

LINK_CHECK_FILES = [
    "docs/PROJECT.md",
    "docs/PROGRESS.md",
    "docs/traceability/需求追踪矩阵.md",
    "docs/contracts/跨模块衔接规则-契约测试清单.md",
    "AGENTS.md",
]

ALLOWED_STATUS = {"未开始", "进行中", "待验收", "已验收", "阻断"}

errors: list[str] = []


def fail(msg: str) -> None:
    errors.append(msg)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def check_requirements() -> None:
    if not SUMS.exists():
        fail("缺少 docs/requirements/SHA256SUMS.txt")
        return
    recorded: dict[str, str] = {}
    for line in SUMS.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if not line:
            continue
        m = re.match(r"^([0-9a-f]{64})\s+\*?(.+)$", line)
        if not m:
            fail(f"SHA256SUMS.txt 格式无法识别: {line}")
            continue
        recorded[m.group(2)] = m.group(1)

    existing = sorted(p.name for p in REQ_DIR.glob("*.md"))
    for name in REQUIRED_REQ_DOCS:
        p = REQ_DIR / name
        if not p.is_file():
            fail(f"缺少需求归档文档: docs/requirements/{name}")
            continue
        if name not in recorded:
            fail(f"SHA256SUMS.txt 未登记: {name}")
        elif sha256(p) != recorded[name]:
            fail(f"归档文档被修改（校验和不符）: {name}")
    if len(existing) != len(REQUIRED_REQ_DOCS):
        fail(f"docs/requirements/ 应恰好包含 {len(REQUIRED_REQ_DOCS)} 份 md，实际 {len(existing)} 份")
    extra = set(recorded) - set(REQUIRED_REQ_DOCS)
    if extra:
        fail(f"SHA256SUMS.txt 含未预期条目: {sorted(extra)}")


def check_required_docs() -> None:
    for rel in REQUIRED_DOCS:
        if not (ROOT / rel).is_file():
            fail(f"缺少必需文件: {rel}")


def check_progress() -> None:
    p = ROOT / "docs/PROGRESS.md"
    if not p.is_file():
        return
    text = p.read_text(encoding="utf-8")
    header = "| 批次 | 任务 | 负责人 | 状态 | 证据 | 北京时间更新时间 |"
    if header not in text:
        fail("PROGRESS.md 缺少规定表头: " + header)
        return
    status_seen_ok = 0
    in_table = False
    for idx, line in enumerate(text.splitlines(), 1):
        if line.strip() == header:
            in_table = True
            continue
        if in_table:
            if not line.strip().startswith("|"):
                break
            cells = [c.strip() for c in line.strip().strip("|").split("|")]
            if len(cells) < 6 or set("".join(cells)) <= set("-: "):
                continue
            status = cells[3]
            if status not in ALLOWED_STATUS:
                fail(f"PROGRESS.md 第 {idx} 行状态非法: {status!r}")
            else:
                status_seen_ok += 1
    if status_seen_ok == 0:
        fail("PROGRESS.md 进度表无有效数据行")


def check_traceability() -> None:
    p = ROOT / "docs/traceability/需求追踪矩阵.md"
    if not p.is_file():
        return
    text = p.read_text(encoding="utf-8")
    for m in range(1, 17):
        if f"模块 {m:02d} " not in text:
            fail(f"追踪矩阵缺少模块 {m:02d} 小节")
        if f"| REQ-{m:02d}-" not in text:
            fail(f"追踪矩阵缺少模块 {m:02d} 的需求条目行")
    if text.count("| REQ-") < 16:
        fail("追踪矩阵需求条目行不足 16 个")


def check_contracts() -> None:
    p = ROOT / "docs/contracts/跨模块衔接规则-契约测试清单.md"
    if not p.is_file():
        return
    text = p.read_text(encoding="utf-8")
    for i in range(1, 17):
        if not re.search(rf"^### CT-{i:02d} ", text, re.M):
            fail(f"契约测试清单缺少 CT-{i:02d}")
    for i in range(1, 5):
        if not re.search(rf"^### CT-B{i:02d} ", text, re.M):
            fail(f"契约测试清单缺少 CT-B{i:02d}")
    for cid in [f"CT-{i:02d}" for i in range(1, 17)] + [f"CT-B{i:02d}" for i in range(1, 5)]:
        block = re.search(rf"^### {cid} .*?(?=^### |\Z)", text, re.M | re.S)
        if block and "失败条件" not in block.group(0):
            fail(f"契约断言 {cid} 缺少失败条件")


def check_links() -> None:
    link_re = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
    for rel in LINK_CHECK_FILES:
        p = ROOT / rel
        if not p.is_file():
            continue
        for line in p.read_text(encoding="utf-8").splitlines():
            for target in link_re.findall(line):
                target = target.strip().split(" ", 1)[0].strip("<>")
                if not target or target.startswith("#"):
                    continue
                if re.match(r"^[a-zA-Z][a-zA-Z0-9+.-]*:", target):
                    continue  # 外链
                path_part = unquote(target.split("#", 1)[0])
                if not path_part:
                    continue
                dest = (p.parent / path_part).resolve()
                if not dest.exists():
                    fail(f"本地链接失效: {rel} -> {target}")


def main() -> int:
    check_requirements()
    check_required_docs()
    check_progress()
    check_traceability()
    check_contracts()
    check_links()
    if errors:
        print("文档基线检查未通过：", file=sys.stderr)
        for e in errors:
            print(f"  - {e}", file=sys.stderr)
        return 1
    print("文档基线检查通过：13 份需求归档校验和一致；治理文档齐全；进度表/追踪矩阵/契约清单结构完整；本地链接有效。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
