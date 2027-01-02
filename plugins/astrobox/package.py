import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import tempfile
import zipfile
from html.parser import HTMLParser
from pathlib import Path


ROOT = Path(__file__).resolve().parent
WEB = ROOT / "web"
DIST = ROOT / "dist"
PREVIEW = DIST / "beta"
STORE = DIST / "kovela"
ARCHIVE = "Kovela.abp"
WASM = "kovela_astrobox.wasm"
LICENSES = {
    "astrobox-sdk-LICENSE": ROOT / "vendor/astrobox-plugin-v5/LICENSE",
    "astrobox-wit-LICENSE": ROOT / "wit/LICENSE",
    "WASI-LICENSE": ROOT / "wit/WASI-LICENSE",
}


def require(condition, message):
    if not condition:
        raise SystemExit(message)


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8"))


def validate_sources():
    sources = read_json(ROOT / "vendor/sources.json")
    for source in sources.values():
        for name, expected in source["files"].items():
            # Git 在 Windows 上可能将工作区换行符转换为 CRLF。
            contents = (ROOT / name).read_bytes().replace(b"\r\n", b"\n")
            require(hashlib.sha256(contents).hexdigest() == expected,
                    f"{name} 与固定版本不符：{source['source']}")

    manifest = read_json(ROOT / "manifest.json")
    fields = {
        "id": "icu.komoridevs.kovela",
        "name": "Kovela",
        "api_level": 5,
        "runtime": "component",
        "wasi_version": 2,
        "storage_dirs": True,
        "entry": WASM,
        "icon": "icon.png",
        "web_entry": "index.html",
        "additional_files": ["index.html", *LICENSES],
    }
    for key, value in fields.items():
        require(manifest.get(key) == value, f"插件清单字段不符：{key}")
    return manifest


class WebEntry(HTMLParser):
    has_script = False
    in_style = False

    def handle_starttag(self, tag, attrs):
        for key, value in attrs:
            if key in ("src", "srcset", "poster") or (tag == "link" and key == "href"):
                require(value and value.startswith("data:"), f"网页引用了未内嵌的资源：{tag}.{key}")
        if tag == "script":
            self.has_script = True
        elif tag == "style":
            self.in_style = True

    def handle_endtag(self, tag):
        if tag == "style":
            self.in_style = False

    def handle_data(self, data):
        if self.in_style:
            require(not re.search(r"@import\b|url\(\s*['\"]?(?!data:|#)[^'\"\s]", data, re.I),
                    "样式表引用了未内嵌的资源")


def validate_package(path, manifest):
    with zipfile.ZipFile(path) as archive:
        expected = {"manifest.json", WASM, "icon.png", *manifest["additional_files"]}
        require(sorted(archive.namelist()) == sorted(expected), "安装包文件清单不符")
        require(json.loads(archive.read("manifest.json")) == manifest, "安装包清单与源码不一致")
        require(archive.getinfo("index.html").file_size <= 8 * 1024 * 1024, "网页超过 8 MiB")
        page = WebEntry()
        page.feed(archive.read("index.html").decode("utf-8"))
        page.close()
        require(page.has_script, "网页中没有内嵌脚本")
        component = archive.read(WASM)
        require(not re.search(rb"wasi:sockets/[\w-]+@0\.2\.", component),
                "V5 不支持 WASI 0.2 sockets，请检查是否通过 std::fs 间接引入")
        require(component.startswith(b"\0asm\x0d\0\x01\0") and
                b"astrobox:psys-web-v5/backend" in component, "缺少 AstroBox V5 后端组件")


def build_preview(manifest):
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version=1", "--locked", "--no-deps"], cwd=ROOT))
    require(metadata["packages"][0]["version"] == manifest["version"],
            "Cargo.toml 与 manifest.json 版本不一致")
    pnpm = shutil.which("pnpm")
    require(pnpm, "未找到 pnpm")
    subprocess.run([pnpm, "run", "build"], cwd=WEB, check=True)
    require([p.name for p in (WEB / "dist").iterdir()] == ["index.html"],
            "网页构建必须只生成一个 index.html")
    subprocess.run(["cargo", "build", "--locked", "--lib", "--release", "--target", "wasm32-wasip2"],
                   cwd=ROOT, check=True)
    target = Path(metadata["target_directory"]) / "wasm32-wasip2/release" / WASM

    DIST.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=DIST) as temp:
        stage = Path(temp)
        for source in [ROOT / "manifest.json", ROOT / "icon.png", target, WEB / "dist/index.html"]:
            shutil.copyfile(source, stage / source.name)
        for name, source in LICENSES.items():
            shutil.copyfile(source, stage / name)
        archive = stage / ARCHIVE
        subprocess.run([pnpm, "exec", "astrobox-pack", "pack", stage, "--out", archive],
                       cwd=WEB, check=True)
        validate_package(archive, manifest)
        # 商店按原始文件逐个下载，确保与 CLI 规范化过的包内清单完全一致。
        with zipfile.ZipFile(archive) as package:
            package.extract("manifest.json", stage)
        PREVIEW.mkdir(exist_ok=True)
        for file in stage.iterdir():
            file.replace(PREVIEW / file.name)
    print("已生成预览包：", PREVIEW / ARCHIVE)


def stable_version(version):
    if not re.fullmatch(r"(?:0|[1-9][0-9]*)(?:\.(?:0|[1-9][0-9]*)){2}", version):
        return None
    return tuple(map(int, version.split(".")))


def publish_store(manifest, version):
    # 发布仅提升本次工作流已验证的归档，不在有写权限的任务中重新安装依赖或构建。
    event = os.getenv("GITHUB_EVENT_NAME")
    require(event in ("push", "workflow_dispatch") and os.getenv("GITHUB_REF") == "refs/heads/main",
            "只能在 main 推送或手动运行时发布")
    require(version == manifest["version"], "确认版本与插件版本不一致")
    current = stable_version(read_json(STORE / "manifest.json")["version"])
    require(current is not None, "商店版本号无效")
    candidate = stable_version(version)
    if event == "push" and (candidate is None or candidate <= current):
        print(f"{version} 不是更高的正式版本，仅保留预览包")
        return
    require(candidate is not None, "只允许发布正式版本")
    require(candidate > current, "发布版本必须高于商店版本")
    index = (ROOT.parents[1] / "index.txt").read_text(encoding="utf-8").splitlines()
    require("plugins/astrobox/dist/kovela" in index, "插件源索引缺少正式目录")
    archive = PREVIEW / ARCHIVE
    validate_package(archive, manifest)
    with zipfile.ZipFile(archive) as package:
        package.extractall(STORE)
    shutil.copyfile(archive, STORE / ARCHIVE)
    print("已准备正式插件源：", STORE)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--publish-store", metavar="VERSION", help="仅限主分支发布正式版")
    args = parser.parse_args()
    source_manifest = validate_sources()
    if args.publish_store is None:
        build_preview(source_manifest)
    else:
        publish_store(source_manifest, args.publish_store)
