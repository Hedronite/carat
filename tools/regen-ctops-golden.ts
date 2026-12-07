#!/usr/bin/env bun
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { bodyLinesOf, complexityOf, ROOT } from "../tests/oracle_facts.ts";

const goldenPath = join(ROOT, "tests/golden/ctops.json");
const keys = Object.keys(JSON.parse(readFileSync(goldenPath, "utf8")) as Record<string, unknown>);
const ctops: Record<string, { complexity: Record<string, { comp: number; line: number }>; bodyLines: Record<string, number> }> = {};
for (const file of keys) {
  ctops[file] = { complexity: complexityOf(file), bodyLines: bodyLinesOf(file) };
}
writeFileSync(goldenPath, JSON.stringify(ctops, null, 2) + "\n");
console.log(`updated ${goldenPath} (${keys.length} modules)`);