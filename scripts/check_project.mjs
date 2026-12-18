import { runPython } from "./python.mjs";

const args = process.argv.slice(2);
if (
  args.length > 1 ||
  (args.length === 1 && !["frontend", "rust"].includes(args[0]))
) {
  console.error("用法：node scripts/check_project.mjs [frontend|rust]");
  process.exit(2);
}

const status = runPython(["scripts/verify_project.py"]);
if (status !== 0) process.exit(status);

const qualityArgs =
  args.length === 1
    ? ["scripts/run_quality.py", args[0]]
    : ["scripts/run_quality.py"];
process.exit(runPython(qualityArgs));
