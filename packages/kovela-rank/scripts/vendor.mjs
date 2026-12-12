// 从仓库根目录运行：node packages/kovela-rank/scripts/vendor.mjs ../watermelon
//
// 库没有任何依赖，就是几个 ES 模块。复制到 <应用>/src/kovela-rank/ 之后，
// 页面里 `import { createKovelaRank } from "../../kovela-rank/index.js"` 即可。
import { copyFile, mkdir, readdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url));
const source = path.resolve(here, "../src");
const pkg = JSON.parse(await readFile(path.resolve(here, "../package.json"), "utf8"));

const targets = process.argv.slice(2);
if (!targets.length) {
  console.error("用法：node scripts/vendor.mjs <快应用项目目录> [...]");
  process.exit(1);
}

for (const target of targets) {
  const app = path.resolve(process.cwd(), target);
  const manifest = JSON.parse(await readFile(path.join(app, "src/manifest.json"), "utf8"));
  const features = (manifest.features || []).map((feature) => feature.name);
  const missing = ["system.interconnect", "system.storage"].filter((name) => !features.includes(name));
  const destination = path.join(app, "src/kovela-rank");
  await mkdir(destination, { recursive: true });
  for (const name of await readdir(source)) {
    if (name.endsWith(".js")) await copyFile(path.join(source, name), path.join(destination, name));
  }
  await writeFile(
    path.join(destination, "VERSION"),
    `kovela-rank ${pkg.version}\n由 packages/kovela-rank/scripts/vendor.mjs 生成，请修改源码而不是这里。\n`,
  );
  console.log(`已复制到 ${path.relative(process.cwd(), destination)}（${manifest.package}）`);
  if (missing.length) console.warn(`  注意：manifest.json 还缺少 features：${missing.join("、")}`);
  if (!features.includes("system.file")) console.warn("  提示：声明 system.file 后才能在手环上显示头像");
}
