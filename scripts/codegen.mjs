// Orchestrate the standard generator and its source-bound ownership report.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import {
  lstatSync,
  mkdirSync,
  readFileSync,
  readdirSync,
  writeFileSync,
} from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const [mode = "generate", target] = process.argv.slice(2);
if (!["generate", "check", "ownership", "reproduce"].includes(mode))
  throw new Error("Expected generate, check, ownership or reproduce DIRECTORY");
if (mode === "reproduce" && !target)
  throw new Error("Expected a reproduction directory");
const output =
  mode === "reproduce"
    ? resolve(target)
    : join(root, "web/generated/hibari");
if (
  mode === "reproduce" &&
  (!lstatSync(output).isDirectory() ||
    lstatSync(output).isSymbolicLink() ||
    readdirSync(output).length)
)
  throw new Error("Reproduction requires an empty private directory");
execFileSync(
  process.execPath,
  [
    join(root, "node_modules/@graphql-codegen/cli/cjs/bin.js"),
    "--config",
    join(root, "codegen.mjs"),
    ...(["check", "ownership"].includes(mode) ? ["--check"] : []),
  ],
  {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, HIBARI_CODEGEN_OUTPUT: output },
  },
);
if (mode === "ownership") {
  const hash = (path) =>
    createHash("sha256")
      .update(readFileSync(join(root, path)))
      .digest("hex");
  const inputs = Object.fromEntries(
    [
      "graphql/schema.graphql",
      "web/graphql/operations.graphql",
      "codegen.mjs",
      "scripts/codegen.mjs",
      "package.json",
      "package-lock.json",
    ].map((path) => [path, hash(path)]),
  );
  const files = Object.fromEntries(
    ["schema.ts", "operations.ts"].map((name) => {
      const path = `web/generated/hibari/${name}`;
      return [path, hash(path)];
    }),
  );
  mkdirSync(join(root, ".craftguild"), { recursive: true });
  writeFileSync(
    join(root, ".craftguild/web-ownership.json"),
    JSON.stringify(
      {
        schema_version: 1,
        owner: "hibari-web-contract",
        generator_revision: hash("package-lock.json"),
        inputs,
        files,
      },
      null,
      2,
    ),
  );
}
