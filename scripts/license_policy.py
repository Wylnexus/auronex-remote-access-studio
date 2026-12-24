#!/usr/bin/env python3
"""Shared license policy and SPDX expression evaluation for release scripts.

This module is the single source of truth used by:
  - scripts/generate_sbom.py   (writes license-audit.json)
  - scripts/check_licenses.py  (independently re-parses the SBOM and re-applies
                                the same policy, then cross-checks the audit)

It only uses the Python standard library, so both offline generation and CI
checks work without third-party packages.

Policy summary (candidate; see docs/LICENSE_AUDIT.md and ADR-009, Q-05/Q-15):
  - Permissive / weakly-copyleft licenses are allowed:
      MIT, MIT-0, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, 0BSD,
      Unlicense, CC0-1.0, Unicode-3.0, Unicode-DFS-2016, BSL-1.0, OpenSSL,
      MPL-2.0 (weak copyleft: allowed, but always listed for review).
  - `OR`: any allowed branch is sufficient; the most permissive branch is
    selected and recorded.  `AND`: every branch must be allowed.  `WITH`: the
    base license must be allowed and the exception must be whitelisted.
  - Review (not blocking): expressions containing AND, WITH, more than two OR
    branches, an optional LGPL / strong-copyleft branch, or MPL-2.0.
  - Blocked: missing/empty license, unparseable expression, unknown token,
    UNLICENSED, non-whitelisted exception, or a strong/weak copyleft license
    that is required (i.e. not merely an optional OR branch with an allowed
    alternative).
  - Cargo's historical `/` separator (e.g. ``MIT/Apache-2.0``) is treated as
    an alias for ``OR`` and the raw string is preserved everywhere.
"""

from __future__ import annotations

import re
from dataclasses import dataclass, field

POLICY_VERSION = "1.0"

#: Licenses accepted as-is.  Order is meaningful only for documentation.
ALLOWED_LICENSES = [
    "MIT",
    "MIT-0",
    "Apache-2.0",
    "BSD-2-Clause",
    "BSD-3-Clause",
    "BSD-1-Clause",
    "ISC",
    "Zlib",
    "0BSD",
    "Unlicense",
    "CC0-1.0",
    "Unicode-3.0",
    "Unicode-DFS-2016",
    "BSL-1.0",
    "OpenSSL",
    "MPL-2.0",
]

#: Allowed licenses that always require a manual review entry.
REVIEW_LICENSES = {
    "MPL-2.0": "MPL-2.0 是文件级弱 copyleft：保留版权与许可证声明；修改 MPL 覆盖文件需按 MPL-2.0 披露",
}

#: Strong copyleft: only acceptable as an unused optional OR branch (review),
#: never as a required license.
STRONG_COPYLEFT_LICENSES = [
    "GPL-2.0-only",
    "GPL-2.0-or-later",
    "GPL-3.0-only",
    "GPL-3.0-or-later",
    "AGPL-3.0-only",
    "AGPL-3.0-or-later",
    "SSPL-1.0",
    "EUPL-1.1",
    "EUPL-1.2",
    "OSL-3.0",
    "CPAL-1.0",
    "CPL-1.0",
    "QPL-1.0",
    "APSL-2.0",
]

#: Weak copyleft other than MPL-2.0: acceptable only as an unused optional OR
#: branch (review); blocked when required.
WEAK_COPYLEFT_LICENSES = [
    "LGPL-2.0-only",
    "LGPL-2.0-or-later",
    "LGPL-2.1-only",
    "LGPL-2.1-or-later",
    "LGPL-3.0-only",
    "LGPL-3.0-or-later",
    "CDDL-1.0",
    "CDDL-1.1",
    "EPL-1.0",
    "EPL-2.0",
    "CPL-1.0",
    "IPL-1.0",
]

#: SPDX exceptions accepted after WITH (must be paired with an allowed base).
WITH_EXCEPTIONS = [
    "LLVM-exception",
    "Unicode-3.0",
]

#: Deprecated/loose identifiers mapped onto canonical policy identifiers.
LICENSE_ALIASES = {
    "GPL-2.0": "GPL-2.0-only",
    "GPL-2.0+": "GPL-2.0-or-later",
    "GPL-3.0": "GPL-3.0-only",
    "GPL-3.0+": "GPL-3.0-or-later",
    "LGPL-2.0": "LGPL-2.0-only",
    "LGPL-2.0+": "LGPL-2.0-or-later",
    "LGPL-2.1": "LGPL-2.1-only",
    "LGPL-2.1+": "LGPL-2.1-or-later",
    "LGPL-3.0": "LGPL-3.0-only",
    "LGPL-3.0+": "LGPL-3.0-or-later",
    "AGPL-3.0": "AGPL-3.0-only",
    "AGPL-3.0+": "AGPL-3.0-or-later",
}

#: Tokens that must never be treated as an allowed license.
UNLICENSED_TOKENS = {"UNLICENSED", "NONE", "NOASSERTION", "NO-LICENSE", "PROPRIETARY"}

#: Legacy Cargo separator treated as OR.
OR_SEPARATORS = ("/",)

#: Most-permissive-first preference ranking used to recommend an OR branch.
PREFERENCE = {
    "MIT": 0,
    "MIT-0": 1,
    "Apache-2.0": 2,
    "BSD-2-Clause": 3,
    "BSD-3-Clause": 4,
    "BSD-1-Clause": 4,
    "ISC": 5,
    "Zlib": 6,
    "0BSD": 7,
    "Unlicense": 8,
    "CC0-1.0": 9,
    "BSL-1.0": 10,
    "Unicode-3.0": 11,
    "Unicode-DFS-2016": 12,
    "OpenSSL": 13,
    "MPL-2.0": 20,
}

_KNOWN_LICENSE_IDS = set(ALLOWED_LICENSES) | set(STRONG_COPYLEFT_LICENSES) | set(WEAK_COPYLEFT_LICENSES)
_STRONG_SET = set(STRONG_COPYLEFT_LICENSES)
_WEAK_SET = set(WEAK_COPYLEFT_LICENSES)
_ALLOWED_SET = set(ALLOWED_LICENSES)

#: Stable review flag codes written to license-audit.json.
REVIEW_FLAG_REASONS = {
    "contains-AND": "含 AND 组合",
    "contains-WITH": "含 WITH 例外",
    "more-than-two-OR-branches": "OR 分支多于两个",
    "optional-LGPL-branch": "含可选 LGPL 分支",
    "optional-copyleft-branch": "含可选强 copyleft 分支",
    "MPL-2.0": "MPL-2.0 弱 copyleft，需保留版权与许可证声明",
}


class LicenseParseError(ValueError):
    """Raised when an SPDX-like license expression cannot be parsed."""


@dataclass(frozen=True)
class Evaluation:
    """Result of applying the policy to one component's license string."""

    license: str | None
    status: str  # "allowed" | "review" | "blocked"
    flags: tuple[str, ...] = ()
    reasons: tuple[str, ...] = ()
    recommendation: str | None = None
    selected: tuple[str, ...] = ()
    unknown: bool = False

    def to_review_entry(self) -> dict:
        return {
            "flags": list(self.flags),
            "reason": "；".join(self.reasons),
            "recommendation": self.recommendation or "",
            "selected": list(self.selected),
        }


# ---------------------------------------------------------------------------
# Tokenizer / parser
# ---------------------------------------------------------------------------

_TOKEN_RE = re.compile(r"\(|\)|[^\s()]+")
_DELIMITERS = {"(", ")"}
_OPERATORS = {"AND", "OR", "WITH"}


def tokenize(expression: str) -> list[str]:
    """Split an SPDX-like expression into tokens.

    Whitespace separates tokens, parentheses are single tokens.  Cargo's
    legacy ``/`` separator is expanded to the ``OR`` operator; ``AND``/``OR``/
    ``WITH`` are recognized case-insensitively as operators.
    """
    tokens: list[str] = []
    for token in _TOKEN_RE.findall(expression):
        if token in _DELIMITERS:
            tokens.append(token)
            continue
        if token in OR_SEPARATORS:
            tokens.append("OR")
            continue
        if any(sep in token for sep in OR_SEPARATORS):
            parts = [part for part in token.split("/") if part]
            if not parts:
                raise LicenseParseError(f"empty license token in {expression!r}")
            for index, part in enumerate(parts):
                if index:
                    tokens.append("OR")
                tokens.append(part)
            continue
        tokens.append(token)
    if not tokens:
        raise LicenseParseError("empty license expression")
    return tokens


class _Parser:
    def __init__(self, tokens: list[str], source: str) -> None:
        self.tokens = tokens
        self.source = source
        self.pos = 0

    def _peek(self) -> str | None:
        return self.tokens[self.pos] if self.pos < len(self.tokens) else None

    def _peek_operator(self) -> str | None:
        token = self._peek()
        if token is None:
            return None
        upper = token.upper()
        return upper if upper in _OPERATORS else None

    def _next(self) -> str:
        token = self._peek()
        if token is None:
            raise LicenseParseError(f"unexpected end of expression in {self.source!r}")
        self.pos += 1
        return token

    def _next_identifier(self, what: str) -> str:
        token = self._next()
        if token in _DELIMITERS or token.upper() in _OPERATORS:
            raise LicenseParseError(f"expected {what} in {self.source!r}, found {token!r}")
        return token

    def parse(self):
        node = self._parse_or()
        if self.pos != len(self.tokens):
            raise LicenseParseError(
                f"unexpected token {self.tokens[self.pos]!r} in {self.source!r}"
            )
        return node

    def _parse_or(self):
        branches = [self._parse_and()]
        while self._peek_operator() == "OR":
            self._next()
            branches.append(self._parse_and())
        if len(branches) == 1:
            return branches[0]
        return ("or", branches)

    def _parse_and(self):
        branches = [self._parse_with()]
        while self._peek_operator() == "AND":
            self._next()
            branches.append(self._parse_with())
        if len(branches) == 1:
            return branches[0]
        return ("and", branches)

    def _parse_with(self):
        node = self._parse_atom()
        if self._peek_operator() == "WITH":
            self._next()
            exception = self._next_identifier("license exception")
            if node[0] != "id":
                raise LicenseParseError(
                    f"WITH must follow a single license id in {self.source!r}"
                )
            node = ("with", node[1], exception)
        return node

    def _parse_atom(self):
        token = self._next()
        if token == "(":
            node = self._parse_or()
            closing = self._next()
            if closing != ")":
                raise LicenseParseError(f"missing ')' in {self.source!r}")
            return node
        if token == ")" or token.upper() in _OPERATORS:
            raise LicenseParseError(f"unexpected token {token!r} in {self.source!r}")
        return ("id", token)


def parse_expression(expression: str):
    """Parse an SPDX-like expression into an AST.

    AST nodes: ``("id", name)``, ``("with", base, exception)``,
    ``("and", [children])``, ``("or", [children])``.
    """
    if not isinstance(expression, str) or not expression.strip():
        raise LicenseParseError("empty license expression")
    return _Parser(tokenize(expression.strip()), expression).parse()


# ---------------------------------------------------------------------------
# Evaluation
# ---------------------------------------------------------------------------


def normalize_license_id(identifier: str) -> str:
    return LICENSE_ALIASES.get(identifier, identifier)


@dataclass
class _Walk:
    ids: list[str] = field(default_factory=list)
    exceptions: list[str] = field(default_factory=list)
    has_and: bool = False
    has_with: bool = False
    or_branch_counts: list[int] = field(default_factory=list)


def _walk(node, acc: _Walk) -> None:
    kind = node[0]
    if kind == "id":
        acc.ids.append(node[1])
        return
    if kind == "with":
        acc.has_with = True
        acc.ids.append(node[1])
        acc.exceptions.append(node[2])
        return
    if kind == "and":
        acc.has_and = True
        for child in node[1]:
            _walk(child, acc)
        return
    if kind == "or":
        acc.or_branch_counts.append(len(node[1]))
        for child in node[1]:
            _walk(child, acc)
        return
    raise LicenseParseError(f"unknown AST node {kind!r}")


def _rank(selected_item: str) -> int:
    base = selected_item.split(" WITH ", 1)[0]
    return PREFERENCE.get(base, 100)


def _select_permissive(node):
    """Return the permissive selection for a node, or None if not possible."""
    kind = node[0]
    if kind == "id":
        name = normalize_license_id(node[1])
        if name in _ALLOWED_SET:
            return (name,)
        return None
    if kind == "with":
        base = normalize_license_id(node[1])
        exception = node[2]
        if base in _ALLOWED_SET and exception in WITH_EXCEPTIONS:
            return (f"{base} WITH {exception}",)
        return None
    if kind == "and":
        selected: list[str] = []
        for child in node[1]:
            child_selection = _select_permissive(child)
            if child_selection is None:
                return None
            selected.extend(child_selection)
        return tuple(selected)
    if kind == "or":
        best = None
        for child in node[1]:
            child_selection = _select_permissive(child)
            if child_selection is None:
                continue
            rank = min(_rank(item) for item in child_selection)
            if best is None or rank < best[0]:
                best = (rank, child_selection)
        return best[1] if best is not None else None
    raise LicenseParseError(f"unknown AST node {kind!r}")


def _order_selected(selected: tuple[str, ...]) -> tuple[str, ...]:
    seen: list[str] = []
    for item in selected:
        if item not in seen:
            seen.append(item)
    return tuple(sorted(seen, key=lambda item: (_rank(item), item)))


def _recommendation(flags: list[str], selected: tuple[str, ...], copyleft_ids: list[str]) -> str:
    parts: list[str] = []
    choice = " + ".join(selected) if selected else "（无）"
    if "contains-AND" in flags:
        parts.append(f"AND 组合须同时满足各许可证，消费侧选择：{choice}")
    else:
        parts.append(f"消费侧选择宽松分支：{choice}")
    if copyleft_ids:
        parts.append(f"不采用 {'/'.join(copyleft_ids)} 分支")
    if "MPL-2.0" in flags:
        parts.append(REVIEW_LICENSES["MPL-2.0"])
    if "contains-WITH" in flags:
        parts.append("保留 WITH 例外声明与基础许可证文本")
    parts.append("保留所选许可证的版权与许可声明")
    return "；".join(parts) + "。"


def evaluate_license(expression: str | None) -> Evaluation:
    """Apply the centralized policy to a raw license string (or None)."""
    if expression is None or not isinstance(expression, str) or not expression.strip():
        return Evaluation(
            license=None,
            status="blocked",
            reasons=("missing-license: 组件未声明许可证",),
            unknown=True,
        )

    raw = expression.strip()
    try:
        ast = parse_expression(raw)
    except LicenseParseError as exc:
        return Evaluation(
            license=raw,
            status="blocked",
            reasons=(f"parse-error: {exc}",),
            unknown=True,
        )

    walk = _Walk()
    _walk(ast, walk)
    normalized_ids = [normalize_license_id(identifier) for identifier in walk.ids]

    unlicensed_ids = [identifier for identifier in normalized_ids if identifier.upper() in UNLICENSED_TOKENS]
    unknown_ids = [
        identifier
        for identifier in normalized_ids
        if identifier not in _KNOWN_LICENSE_IDS and identifier.upper() not in UNLICENSED_TOKENS
    ]
    bad_exceptions = [exc for exc in walk.exceptions if exc not in WITH_EXCEPTIONS]

    if unknown_ids or unlicensed_ids or bad_exceptions:
        reasons: list[str] = []
        if unlicensed_ids:
            reasons.append(f"unlicensed: {', '.join(sorted(set(unlicensed_ids)))}")
        if unknown_ids:
            reasons.append(f"unknown-license-token: {', '.join(sorted(set(unknown_ids)))}")
        if bad_exceptions:
            reasons.append(f"exception-not-whitelisted: {', '.join(sorted(set(bad_exceptions)))}")
        return Evaluation(
            license=raw,
            status="blocked",
            reasons=tuple(reasons),
            unknown=True,
        )

    selection = _select_permissive(ast)
    if selection is None:
        reasons = []
        strong = sorted({i for i in normalized_ids if i in _STRONG_SET})
        weak = sorted({i for i in normalized_ids if i in _WEAK_SET})
        if strong:
            reasons.append(f"strong-copyleft-required: {', '.join(strong)}")
        if weak:
            reasons.append(f"weak-copyleft-required: {', '.join(weak)}")
        if not reasons:
            reasons.append("no-allowed-license-branch")
        return Evaluation(
            license=raw,
            status="blocked",
            reasons=tuple(reasons),
        )

    selected = _order_selected(selection)
    flags: list[str] = []
    if walk.has_and:
        flags.append("contains-AND")
    if walk.has_with:
        flags.append("contains-WITH")
    if any(count > 2 for count in walk.or_branch_counts):
        flags.append("more-than-two-OR-branches")
    weak_ids = sorted({i for i in normalized_ids if i in _WEAK_SET})
    strong_ids = sorted({i for i in normalized_ids if i in _STRONG_SET})
    mpl_present = "MPL-2.0" in normalized_ids or any(
        item == "MPL-2.0" or item.startswith("MPL-2.0 WITH ") for item in selected
    )
    if weak_ids:
        flags.append("optional-LGPL-branch" if all(i.startswith("LGPL-") for i in weak_ids) else "optional-weak-copyleft-branch")
    if strong_ids:
        flags.append("optional-copyleft-branch")
    if mpl_present:
        flags.append("MPL-2.0")

    if not flags:
        return Evaluation(license=raw, status="allowed", selected=selected)

    reasons = [REVIEW_FLAG_REASONS.get(flag, flag) for flag in flags]
    copyleft_ids = strong_ids + weak_ids
    return Evaluation(
        license=raw,
        status="review",
        flags=tuple(flags),
        reasons=tuple(reasons),
        recommendation=_recommendation(flags, selected, copyleft_ids),
        selected=selected,
    )


def evaluate_inventory(
    cargo_inventory: dict,
    npm_inventory: dict,
) -> dict:
    """Evaluate all components and build the license-audit.json document.

    ``cargo_inventory`` and ``npm_inventory`` follow the cache formats from the
    stage 10 contract (maps keyed by ``<name>@<version>``).  The returned dict
    is deterministic except for the caller-injected ``generatedAt`` value.
    """
    statuses: dict[str, list[dict]] = {"allowed": [], "review": [], "blocked": []}
    blocked: list[dict] = []
    review: list[dict] = []
    unknown_count = 0
    license_counts: dict[str, int] = {}
    license_counts_by_eco: dict[str, dict[str, int]] = {"cargo": {}, "npm": {}}
    counts = {"cargo": len(cargo_inventory), "npm": len(npm_inventory)}

    def handle(ecosystem: str, key: str, entry: dict) -> None:
        nonlocal unknown_count
        evaluation = evaluate_license(entry.get("license"))
        raw = evaluation.license if evaluation.license is not None else "<missing>"
        license_counts[raw] = license_counts.get(raw, 0) + 1
        eco_counts = license_counts_by_eco[ecosystem]
        eco_counts[raw] = eco_counts.get(raw, 0) + 1
        if evaluation.unknown:
            unknown_count += 1
        base = {
            "name": entry.get("name", key.rsplit("@", 1)[0]),
            "version": entry.get("version", key.rsplit("@", 1)[1] if "@" in key else ""),
            "ecosystem": ecosystem,
            "license": evaluation.license,
        }
        if evaluation.status == "allowed":
            statuses["allowed"].append(base)
            return
        if evaluation.status == "review":
            item = dict(base)
            item.update(evaluation.to_review_entry())
            item["status"] = "review"
            review.append(item)
            return
        item = dict(base)
        item["reason"] = "；".join(evaluation.reasons)
        item["reasons"] = list(evaluation.reasons)
        item["status"] = "blocked"
        if evaluation.unknown:
            item["unknown"] = True
        blocked.append(item)

    for key in sorted(cargo_inventory):
        handle("cargo", key, cargo_inventory[key])
    for key in sorted(npm_inventory):
        handle("npm", key, npm_inventory[key])

    review.sort(key=lambda item: (item["ecosystem"], item["name"], item["version"]))
    blocked.sort(key=lambda item: (item["ecosystem"], item["name"], item["version"]))

    summary = {
        "total": counts["cargo"] + counts["npm"],
        "cargo": counts["cargo"],
        "npm": counts["npm"],
        "allowed": len(statuses["allowed"]),
        "review": len(review),
        "blocked": len(blocked),
        "unknown": unknown_count,
    }
    return {
        "schemaVersion": 1,
        "generatedAt": None,  # filled by caller
        "version": None,  # filled by caller
        "application": "Auronex Remote Access Studio",
        "policy": policy_document(),
        "summary": summary,
        "blocked": blocked,
        "review": review,
        "licenseCounts": dict(sorted(license_counts.items())),
        "licenseCountsByEcosystem": {
            eco: dict(sorted(values.items())) for eco, values in license_counts_by_eco.items()
        },
    }


def policy_document() -> dict:
    """Machine-readable description of the centralized policy."""
    return {
        "policyVersion": POLICY_VERSION,
        "allowed": sorted(ALLOWED_LICENSES),
        "reviewLicenses": sorted(REVIEW_LICENSES),
        "withExceptions": sorted(WITH_EXCEPTIONS),
        "reviewRules": (
            "review (non-blocking, recorded with a per-component recommendation) when an "
            "expression contains AND, contains WITH, has more than two OR branches, has an "
            "optional LGPL or strong-copyleft OR branch, or includes MPL-2.0"
        ),
        "reviewFlags": sorted(REVIEW_FLAG_REASONS),
        "blocked": [
            "missing or empty license",
            "unparseable license expression",
            "unknown license token or UNLICENSED",
            "WITH exception not in whitelist",
            "strong copyleft (GPL/AGPL/SSPL/EUPL/...) or non-MPL weak copyleft (LGPL/CDDL/EPL/...) when required or the only branch",
        ],
        "strongCopyleft": sorted(STRONG_COPYLEFT_LICENSES),
        "weakCopyleft": sorted(WEAK_COPYLEFT_LICENSES),
        "legacyOrSeparators": list(OR_SEPARATORS),
        "notes": (
            "OR: any allowed branch is sufficient and the most permissive branch is selected; "
            "AND: every branch must be allowed; WITH: base license must be allowed and the "
            "exception must be whitelisted. Cargo's legacy '/' separator is treated as OR. "
            "unknown counts components whose license is missing, unparseable, unlicensed, "
            "contains an unknown token, or uses a non-whitelisted exception. This policy is a "
            "candidate pending legal confirmation (Q-05/Q-15, ADR-009)."
        ),
    }
