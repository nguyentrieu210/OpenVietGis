#!/usr/bin/env node
// SPEC 085 migration conversion helper (UNVERIFIED draft generator).
//
// Extracts the literal SQL of Alembic revisions into the `<stem>.up.sql` /
// `<stem>.down.sql` pairs read by `ovg-migrate`. Handled exactly: op.execute with
// adjacent or `+` joined string literals, f-strings over string constants (module
// level or assigned inside the function), and `for x in <literal sequence>:` loops
// that are unrolled. Anything else (helper calls, op.create_table, get_bind,
// .replace/.format, conditionals) stays as a `-- TODO(flagged)` line and is listed
// in the report: a human must finish that revision. Never overwrites an existing
// file unless --force.
//
//   node tools/alembic_to_sql.mjs [--versions DIR] [--out DIR] [--only STEM] [--force] [--dry-run]
import fs from "node:fs";
import crypto from "node:crypto";
import path from "node:path";

const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : fallback;
};
const versionsDir = opt("--versions", "apps/api/migrations/versions");
const outDir = opt("--out", "apps/api/migrations/sql");
const only = opt("--only", null);
const force = args.includes("--force");
const dryRun = args.includes("--dry-run");

const isSpace = (c) => c === " " || c === "\t" || c === "\n" || c === "\r";

/** Parse one Python string literal at `i`; null when none starts there. */
function parseLiteral(src, i) {
  const m = /^([rRfFbBuU]{0,2})('''|"""|'|")/.exec(src.slice(i, i + 5));
  if (!m) return null;
  const prefix = m[1].toLowerCase();
  const quote = m[2];
  let j = i + m[0].length;
  let raw = "";
  while (j < src.length) {
    if (src.startsWith(quote, j)) return { prefix, raw, end: j + quote.length };
    if (src[j] === "\\") {
      raw += src.slice(j, j + 2);
      j += 2;
      continue;
    }
    raw += src[j++];
  }
  throw new Error("unterminated string literal");
}

function unescape(raw) {
  return raw.replace(/\\(\r?\n|\\|'|"|n|t)/g, (_, c) =>
    c === "n" ? "\n" : c === "t" ? "\t" : c.startsWith("\n") || c.startsWith("\r") ? "" : c,
  );
}

/** Literal value with f-string substitution of known string constants. */
function literalValue(lit, env, flags) {
  let text = lit.prefix.includes("r") ? lit.raw : unescape(lit.raw);
  if (!lit.prefix.includes("f")) return text;
  return text.replace(/\{\{|\}\}|\{([^{}]*)\}/g, (all, expr) => {
    if (all === "{{") return "{";
    if (all === "}}") return "}";
    const name = expr.trim();
    if (typeof env[name] === "string") return env[name];
    flags.push(`unresolved f-string expression {${name}}`);
    return `{{TODO:${name}}}`;
  });
}

/** `lit (+ lit | lit)*` up to (not including) a `stop` char; null if not purely literal. */
function parseStringExpr(src, i, env, flags, stop) {
  let value = "";
  let seen = false;
  let j = i;
  for (;;) {
    while (j < src.length && (isSpace(src[j]) || src[j] === "+")) {
      if (src[j] === "\n" && stop.includes("\n")) return seen ? { value, end: j } : null;
      j++;
    }
    if (src[j] === "#") {
      while (j < src.length && src[j] !== "\n") j++;
      continue;
    }
    if (j >= src.length) return seen ? { value, end: j } : null;
    if (stop.includes(src[j])) return seen ? { value, end: j } : null;
    const lit = parseLiteral(src, j);
    if (!lit) {
      // A module-level string constant used as a whole operand: `op.execute(_BASE)`.
      const ident = /^[A-Za-z_]\w*/.exec(src.slice(j, j + 80));
      const after = ident ? src[j + ident[0].length] : "";
      if (!ident || typeof env[ident[0]] !== "string" || !(isSpace(after) || after === "+" || stop.includes(after))) {
        return null;
      }
      value += env[ident[0]];
      seen = true;
      j += ident[0].length;
      continue;
    }
    value += literalValue(lit, env, flags);
    seen = true;
    j = lit.end;
  }
}

/** Literal sequence expression: seq | NAME | reversed(expr), joined by `+`. */
function parseSequence(src, i, env) {
  const skip = () => {
    while (i < src.length && isSpace(src[i])) i++;
  };
  const term = () => {
    skip();
    if (src[i] === "(" || src[i] === "[") {
      const close = src[i] === "(" ? ")" : "]";
      i++;
      const items = [];
      for (;;) {
        skip();
        if (src[i] === close) {
          i++;
          return items;
        }
        if (src[i] === ",") {
          i++;
          continue;
        }
        if (src[i] === "(" || src[i] === "[") {
          items.push(term());
          continue;
        }
        const lit = parseLiteral(src, i);
        if (!lit || lit.prefix.includes("f")) return null;
        items.push(lit.prefix.includes("r") ? lit.raw : unescape(lit.raw));
        i = lit.end;
      }
    }
    const name = /^[A-Za-z_][A-Za-z0-9_]*/.exec(src.slice(i));
    if (!name) return null;
    i += name[0].length;
    if (name[0] === "reversed") {
      skip();
      if (src[i] !== "(") return null;
      i++;
      const inner = expr();
      skip();
      if (!inner || src[i] !== ")") return null;
      i++;
      return [...inner].reverse();
    }
    return Array.isArray(env[name[0]]) ? env[name[0]] : null;
  };
  const expr = () => {
    let acc = term();
    if (!acc) return null;
    for (;;) {
      skip();
      if (src[i] !== "+") return acc;
      i++;
      const next = term();
      if (!next) return null;
      acc = [...acc, ...next];
    }
  };
  const value = expr();
  skip();
  return value ? { value, end: i } : null;
}

function parseHeader(src, name) {
  const m = new RegExp(`^${name}\\s*(?::[^=\\n]+)?=\\s*`, "m").exec(src);
  if (!m) return null;
  let i = m.index + m[0].length;
  if (src.startsWith("None", i)) return [];
  const ids = [];
  const stop = src[i] === "(" ? ")" : "\n";
  for (; i < src.length && src[i] !== stop; i++) {
    const lit = parseLiteral(src, i);
    if (lit) {
      ids.push(lit.raw);
      i = lit.end - 1;
    }
  }
  return ids;
}

/** Module-level string and literal-sequence constants. */
function moduleEnv(src) {
  const env = {};
  const re = /^([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=\n]+)?=\s*/gm;
  for (let m; (m = re.exec(src)); ) {
    if (m[1] === "revision") continue;
    const i = m.index + m[0].length;
    const paren = src[i] === "(";
    const text = parseStringExpr(src, paren ? i + 1 : i, env, [], paren ? ")" : "\n");
    if (text) {
      env[m[1]] = text.value;
      continue;
    }
    const seq = /^[(\[]/.test(src.slice(i, i + 1)) ? parseSequence(src, i, env) : null;
    if (seq) env[m[1]] = seq.value;
  }
  // Zero-argument module helpers can be inlined where they are called.
  env.__fn = {};
  for (const h of src.matchAll(/^def (_\w+)\(\)[^:\n]*:/gm)) env.__fn[h[1]] = functionBody(src, h[1]);
  return env;
}

function functionBody(src, name) {
  const m = new RegExp(`^def ${name}\\([^)]*\\)[^:\\n]*:[^\\n]*\\n`, "m").exec(src);
  if (!m) return null;
  const rest = src.slice(m.index + m[0].length);
  const end = /^\S/m.exec(rest);
  return rest.slice(0, end ? end.index : rest.length);
}

const indentOf = (line) => /^ */.exec(line)[0].length;

/** `for a, b in <sequence>:` -> {targets, items, bodyEnd}; null if not literal. */
function parseFor(lines, n, env) {
  if (!/^\s*for\s/.test(lines[n])) return null;
  // The header may span lines: join until brackets balance and it ends with ":".
  let header = lines[n];
  let last = n;
  const open = (t) => (t.match(/[([]/g) ?? []).length - (t.match(/[)\]]/g) ?? []).length;
  while (open(header) > 0 && last + 1 < lines.length) header += "\n" + lines[++last];
  const m = /^(\s*)for\s+(.+?)\s+in\s+([\s\S]+):\s*$/.exec(header);
  if (!m) return null;
  const seq = parseSequence(m[3], 0, env);
  if (!seq || seq.end !== m[3].length) return null;
  const targets = m[2].replace(/[()]/g, "").split(",").map((t) => t.trim());
  let end = last + 1;
  while (end < lines.length && (!lines[end].trim() || indentOf(lines[end]) > m[1].length)) end++;
  return { targets, items: seq.value, body: lines.slice(last + 1, end), end };
}

/** Raw top-level arguments of `name(...)` whose "(" ends at `start - 1`. */
function splitCall(text, start) {
  const args = [];
  let depth = 0;
  let cur = "";
  for (let i = start; i < text.length; i++) {
    const lit = parseLiteral(text, i);
    if (lit) {
      cur += text.slice(i, lit.end);
      i = lit.end - 1;
      continue;
    }
    const c = text[i];
    if (c === "(" || c === "[") depth++;
    if (c === ")" || c === "]") {
      if (depth === 0) {
        if (cur.trim()) args.push(cur.trim());
        return { args, end: i };
      }
      depth--;
    }
    if (c === "," && depth === 0) {
      args.push(cur.trim());
      cur = "";
      continue;
    }
    cur += c;
  }
  return null;
}

/** A call argument as a string (literal or known constant) or string array. */
function argValue(raw, env) {
  if (/^[A-Za-z_]\w*$/.test(raw)) return typeof env[raw] === "string" ? env[raw] : undefined;
  const seq = parseSequence(raw, 0, env);
  if (seq && seq.end === raw.length) return seq.value;
  const text = parseStringExpr(raw, 0, env, [], "\u0000");
  return text ? text.value : undefined;
}

/** op.drop_table / op.drop_constraint / op.create_unique_constraint as plain SQL. */
function convertOp(text, env) {
  const m = /^op\.(drop_table|drop_constraint|create_unique_constraint)\(/.exec(text);
  if (!m) return null;
  const call = splitCall(text, m[0].length);
  if (!call) return null;
  const kw = {};
  const pos = [];
  for (const a of call.args) {
    const k = /^([A-Za-z_]\w*)\s*=\s*([\s\S]*)$/.exec(a);
    if (k) kw[k[1]] = argValue(k[2], env);
    else pos.push(argValue(a, env));
  }
  const q = (table) => (kw.schema ? `${kw.schema}.${table}` : table);
  const isText = (v) => typeof v === "string";
  let sql = null;
  if (m[1] === "drop_table" && isText(pos[0])) sql = `DROP TABLE ${q(pos[0])};`;
  if (m[1] === "drop_constraint" && pos.length === 2 && pos.every(isText)) {
    sql = `ALTER TABLE ${q(pos[1])} DROP CONSTRAINT ${pos[0]};`;
  }
  if (m[1] === "create_unique_constraint" && pos.length === 3 && isText(pos[0]) && isText(pos[1]) && Array.isArray(pos[2])) {
    sql = `ALTER TABLE ${q(pos[1])} ADD CONSTRAINT ${pos[0]} UNIQUE (${pos[2].join(", ")});`;
  }
  return sql ? { sql, consumed: text.slice(0, call.end + 1) } : null;
}

function convertBody(body, parentEnv, nested = false) {
  const env = { ...parentEnv };
  const out = [];
  const flags = [];
  let calls = 0;
  let extra = 0;
  const lines = body.split("\n");
  const offsetOf = (n) => lines.slice(0, n).join("\n").length + (n ? 1 : 0);
  for (let n = 0; n < lines.length; n++) {
    const line = lines[n];
    const trimmed = line.trim();
    const indent = indentOf(line);
    if (!trimmed || trimmed === "pass") continue;
    if (trimmed.startsWith("#")) {
      out.push(`-- ${trimmed.replace(/^#\s?/, "")}`);
      continue;
    }
    const loop = parseFor(lines, n, env);
    if (loop) {
      loop.items.forEach((item, round) => {
        const values = loop.targets.length === 1 ? [item] : item;
        const scoped = { ...env };
        loop.targets.forEach((t, k) => (scoped[t] = values[k]));
        const inner = convertBody(loop.body.join("\n"), scoped, true);
        flags.push(...inner.flags);
        if (round === 0) {
          calls += inner.calls;
          extra += inner.extra;
        }
        if (inner.sql) out.push(inner.sql);
      });
      n = loop.end - 1;
      continue;
    }
    const assign = /^([A-Za-z_][A-Za-z0-9_]*)\s*(?::[^=\n]+)?=\s*(?!=)/.exec(trimmed);
    if (assign) {
      const start = offsetOf(n) + line.indexOf(assign[0]) + assign[0].length;
      const paren = body[start] === "(";
      const text = parseStringExpr(body, paren ? start + 1 : start, env, [], paren ? ")" : "\n");
      if (text) {
        env[assign[1]] = text.value;
        n += body.slice(start, text.end).split("\n").length - 1;
        continue;
      }
    }
    if (trimmed.startsWith("op.execute(")) {
      const start = offsetOf(n) + line.indexOf("op.execute(") + "op.execute(".length;
      const local = [];
      const parsed = parseStringExpr(body, start, env, local, ")");
      if (parsed) {
        // Only the statement's outer whitespace goes: function bodies (prosrc) stay byte-exact.
        let sql = parsed.value.trim();
        if (!sql.endsWith(";")) sql += ";";
        if (indent > 4 && !nested) local.push("inside a branch");
        if (local.length) {
          flags.push(...local.map((f) => `line ${n + 1}: ${f}`));
          out.push(`-- TODO(flagged): ${local.join("; ")}`);
        }
        out.push(sql);
        calls++;
        n += body.slice(start, parsed.end).split("\n").length - 1;
        continue;
      }
    }
    if (trimmed.startsWith("op.")) {
      const rest = lines.slice(n).join("\n").trim();
      const op = convertOp(rest, env);
      if (op) {
        out.push(op.sql);
        n += op.consumed.split("\n").length - 1;
        continue;
      }
    }
    const helper = /^(_\w+)\(\)$/.exec(trimmed);
    if (helper && typeof env.__fn?.[helper[1]] === "string") {
      const inner = convertBody(env.__fn[helper[1]], env, true);
      flags.push(...inner.flags);
      calls += inner.calls;
      extra += env.__fn[helper[1]].split("op.execute(").length - 1 + inner.extra;
      if (inner.sql) out.push(inner.sql);
      continue;
    }
    if (/^(for|if|elif|else|while|with|try)\b/.test(trimmed) || /\bop\.|get_bind|\w+\(/.test(trimmed)) {
      flags.push(`line ${n + 1}: ${trimmed.slice(0, 80)}`);
      out.push(`-- TODO(flagged): ${trimmed}`);
    }
  }
  return { sql: out.join("\n\n"), flags, calls, extra };
}

fs.mkdirSync(outDir, { recursive: true });
const report = [];
for (const file of fs.readdirSync(versionsDir).filter((f) => f.endsWith(".py") && f !== "__init__.py").sort()) {
  const stem = file.slice(0, -3);
  if (only && stem !== only) continue;
  const src = fs.readFileSync(path.join(versionsDir, file), "utf8").replace(/\r\n/g, "\n");
  const id = parseHeader(src, "revision")?.[0];
  const down = parseHeader(src, "down_revision") ?? [];
  if (!id) {
    report.push(`${stem}: no revision id`);
    continue;
  }
  const env = moduleEnv(src);
  const parts = {};
  const allFlags = [];
  for (const [fn, suffix] of [["upgrade", "up"], ["downgrade", "down"]]) {
    const bodyText = functionBody(src, fn) ?? "";
    const { sql, flags, calls, extra } = convertBody(bodyText, env);
    const expected = bodyText.split("op.execute(").length - 1 + extra;
    if (calls !== expected) flags.push(`op.execute sites: expected ${expected}, converted ${calls}`);
    allFlags.push(...flags.map((f) => `${fn}: ${f}`));
    const header = suffix === "up"
      ? `-- revision: ${id}\n-- down_revision: ${down.length ? down.join(", ") : "none"}\n`
      : `-- revision: ${id}\n`;
    parts[suffix] = `${header}-- Draft converted from versions/${file} ${fn}() by tools/alembic_to_sql.mjs. UNVERIFIED.\n${sql ? sql + "\n" : ""}`;
  }
  for (const suffix of ["up", "down"]) {
    const target = path.join(outDir, `${stem}.${suffix}.sql`);
    if (fs.existsSync(target) && !force) continue;
    if (!dryRun) fs.writeFileSync(target, parts[suffix]);
  }
  report.push(`${stem}: ${allFlags.length ? "FLAGGED " + allFlags.join(" | ") : "ok"}`);
}
console.log(report.join("\n"));

// --lock: pin every converted pair in revisions.lock.json (what `ovg-migrate verify` checks)
// after cross-checking each SQL header against its Alembic source. Same checksum rule as the
// Rust runner: SHA-256 of the text with CRLF normalised to LF.
if (args.includes("--lock")) {
  const sha = (text) => crypto.createHash("sha256").update(text.replace(/\r\n/g, "\n"), "utf8").digest("hex");
  const lockPath = path.join(outDir, "revisions.lock.json");
  let engine = "native";
  try {
    engine = JSON.parse(fs.readFileSync(lockPath, "utf8")).default_engine ?? engine;
  } catch {
    // first run: new lock: native is the Rust-candidate default
  }
  const revisions = {};
  const problems = [];
  for (const file of fs.readdirSync(versionsDir).filter((f) => f.endsWith(".py") && f !== "__init__.py").sort()) {
    const stem = file.slice(0, -3);
    const raw = fs.readFileSync(path.join(versionsDir, file), "utf8");
    const src = raw.replace(/\r\n/g, "\n");
    const id = parseHeader(src, "revision")?.[0];
    const parents = (parseHeader(src, "down_revision") ?? []).join(", ") || "none";
    const upText = fs.readFileSync(path.join(outDir, `${stem}.up.sql`), "utf8");
    const downText = fs.readFileSync(path.join(outDir, `${stem}.down.sql`), "utf8");
    const header = (text, key) => new RegExp(`^-- ${key}: (.*)$`, "m").exec(text)?.[1].trim();
    if (header(upText, "revision") !== id || header(downText, "revision") !== id) problems.push(`${stem}: revision header differs from ${id}`);
    if (header(upText, "down_revision") !== parents) problems.push(`${stem}: down_revision header differs from ${parents}`);
    for (const text of [upText, downText]) if (/TODO\(flagged\)|\{\{TODO:/.test(text)) problems.push(`${stem}: unfinished draft`);
    revisions[id] = { python: file, python_sha256: sha(raw), up_sha256: sha(upText), down_sha256: sha(downText) };
  }
  if (problems.length) {
    console.error(problems.join("\n"));
    process.exit(1);
  }
  const sorted = Object.fromEntries(Object.entries(revisions).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
  if (!dryRun) fs.writeFileSync(lockPath, JSON.stringify({ schema: 1, default_engine: engine, revisions: sorted }, null, 2) + "\n");
  console.log(`pinned ${Object.keys(sorted).length} revisions`);
}
