import { existsSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";

export const ROOT = join(import.meta.dir, "..");

export function sh(cmd: string[], extraEnv: Record<string, string> = {}) {
  const r = Bun.spawnSync({
    cmd,
    cwd: ROOT,
    env: { ...process.env, NIX_HARDENING_ENABLE: "", NIX_CFLAGS_COMPILE: "", NIX_LDFLAGS: "", ...extraEnv },
  });
  return { code: r.exitCode, out: r.stdout.toString(), err: r.stderr.toString() };
}

const EXTRACT_GUARDS = [
  "-fsanitize=signed-integer-overflow,unsigned-integer-overflow,shift,integer-divide-by-zero,bounds,implicit-integer-truncation,pointer-overflow",
  "-fsanitize-trap=all",
];

export function factsOf(file: string) {
  const slug = file.replace(/[/.]/g, "_");
  const out = join(ROOT, "build/facts", `${slug}.facts.json`);
  mkdirSync(join(ROOT, "build/facts"), { recursive: true });
  const cc = process.env.CARAT_ANALYSIS_CC ?? process.env.CARAT_CC ?? "clang";
  const plugin = process.env.CARAT_EXTRACTOR_PLUGIN;
  if (!plugin) throw new Error("CARAT_EXTRACTOR_PLUGIN is required for facts oracle tests");
  if (process.env.CARAT_NO_FACTS_CACHE === "1" && existsSync(out)) {
    Bun.spawnSync(["rm", "-f", out]);
  }
  if (!existsSync(out)) {
    const linuxPosix = process.platform === "linux" ? ["-D_POSIX_C_SOURCE=200809L"] : [];
    const r = sh(
      [
        cc,
        "-std=c23",
        "-Iinclude",
        "-Iexamples",
        "-Itests",
        "-O0",
        ...linuxPosix,
        ...EXTRACT_GUARDS,
        `-fplugin=${plugin}`,
        `-fpass-plugin=${plugin}`,
        "-S",
        "-emit-llvm",
        "-o",
        "/dev/null",
        file,
      ],
      {
        CARAT_FACTS_OUT: out,
        CARAT_INCLUDE: `${process.env.CARAT_INCLUDE_DIR ?? join(ROOT, "include")}:${process.env.CARAT_RUNTIME_DIR ?? join(ROOT, "src")}`,
      },
    );
    if (r.code !== 0) throw new Error(`facts extract failed for ${file}: ${r.err || r.out}`);
  }
  return JSON.parse(readFileSync(out, "utf8")) as {
    functions?: {
      name: string;
      defined?: boolean;
      file?: string;
      complexity: number;
      body_range?: { start_line: number; start_col: number; end_line: number };
    }[];
  };
}

export function complexityOf(file: string) {
  const doc = factsOf(file);
  const out: Record<string, { comp: number; line: number }> = {};
  for (const fn of doc.functions ?? []) {
    if (fn.defined && fn.file === file && fn.body_range)
      out[fn.name] = { comp: fn.complexity, line: fn.body_range.start_line };
  }
  return out;
}

export function bodyLinesOf(file: string) {
  const doc = factsOf(file);
  const lines: Record<string, number> = {};
  for (const fn of doc.functions ?? []) {
    if (fn.defined && fn.file === file && fn.body_range) {
      const { start_line: a, start_col: ac, end_line: b } = fn.body_range;
      for (let i = a; i <= b; i++) lines[String(i)] = i === a ? ac : 0;
    }
  }
  return lines;
}