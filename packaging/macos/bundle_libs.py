#!/usr/bin/env python3
"""Copy Homebrew libraries into a macOS app bundle and rewrite load paths."""

import os
import shutil
import subprocess
import sys
from pathlib import Path

SYSTEM_PREFIXES = ("/usr/lib/", "/System/")


def run(args: list[str], capture: bool = False) -> str:
    result = subprocess.run(args, check=True, text=True, capture_output=capture)
    return result.stdout if capture else ""


def is_macho(path: Path) -> bool:
    if not path.is_file() or path.is_symlink():
        return False
    try:
        return run(["file", "-b", str(path)], capture=True).startswith("Mach-O")
    except subprocess.CalledProcessError:
        return False


def dependencies(path: Path) -> list[str]:
    output = run(["otool", "-L", str(path)], capture=True)
    deps = []
    for line in output.splitlines()[1:]:
        dep = line.strip().split(" (compatibility", 1)[0].strip()
        if dep:
            deps.append(dep)
    return deps


def rpaths(path: Path) -> list[str]:
    output = run(["otool", "-l", str(path)], capture=True)
    lines = output.splitlines()
    result = []
    for index, line in enumerate(lines):
        if line.strip() != "cmd LC_RPATH":
            continue
        for detail in lines[index + 1 : index + 4]:
            stripped = detail.strip()
            if stripped.startswith("path "):
                result.append(stripped.split()[1])
                break
    return result


def ensure_rpath(path: Path, rpath: str) -> None:
    if rpath in rpaths(path):
        return
    subprocess.run(
        ["install_name_tool", "-add_rpath", rpath, str(path)],
        check=False,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def resolve_dependency(
    binary: Path, origin: Path, dependency: str, app: Path
) -> Path | None:
    executable_dir = str(app / "Contents/MacOS")
    loader_dir = str(origin.parent)
    if dependency.startswith("@rpath/"):
        suffix = dependency[len("@rpath/") :]
        for rpath in rpaths(binary):
            base = rpath.replace("@loader_path", loader_dir).replace(
                "@executable_path", executable_dir
            )
            candidate = Path(base) / suffix
            if candidate.exists():
                return candidate
        return None
    if dependency.startswith(("@loader_path/", "@executable_path/")):
        candidate = Path(
            dependency.replace("@loader_path", loader_dir).replace(
                "@executable_path", executable_dir
            )
        )
        return candidate if candidate.exists() else None
    if dependency.startswith("/"):
        candidate = Path(dependency)
        return candidate if candidate.exists() else None
    return None


def rpath_for(path: Path, app: Path, frameworks: Path) -> str:
    if path == app / "Contents/MacOS/stitchhub":
        return "@executable_path/../Frameworks"
    if frameworks in path.parents:
        return "@loader_path"
    relative = os.path.relpath(frameworks, path.parent)
    return "@loader_path/" + relative.replace(os.sep, "/")


def main() -> int:
    if len(sys.argv) not in (2, 3):
        print("usage: bundle_libs.py <StitchHub.app> [prefix]", file=sys.stderr)
        return 2
    app = Path(sys.argv[1]).resolve()
    prefix = Path(sys.argv[2]).resolve() if len(sys.argv) == 3 else None
    frameworks = app / "Contents/Frameworks"
    resources = app / "Contents/Resources"
    executable = app / "Contents/MacOS/stitchhub"
    frameworks.mkdir(parents=True, exist_ok=True)

    queue: list[tuple[Path, Path]] = [(executable, executable)]
    if (resources / "lib").is_dir():
        for root, _, files in os.walk(resources / "lib"):
            for name in files:
                candidate = Path(root) / name
                if not is_macho(candidate):
                    continue
                relative = candidate.relative_to(resources)
                origin = prefix / relative if prefix else candidate
                if not origin.exists():
                    origin = candidate
                queue.append((candidate, origin))

    processed: list[Path] = []
    seen_binaries: set[Path] = set()
    while queue:
        binary, origin = queue.pop(0)
        binary = binary.resolve()
        if binary in seen_binaries:
            continue
        seen_binaries.add(binary)
        processed.append(binary)

        for dependency in dependencies(binary):
            if dependency.startswith(SYSTEM_PREFIXES):
                continue
            source = resolve_dependency(binary, origin, dependency, app)
            if source is None:
                continue
            source = source.resolve()
            if source == binary or app in source.parents:
                continue
            base = source.name
            target = frameworks / base
            if not target.exists():
                shutil.copy2(source, target, follow_symlinks=True)
                run(["install_name_tool", "-id", f"@rpath/{base}", str(target)])
                queue.append((target, source))
            run(["install_name_tool", "-change", dependency, f"@rpath/{base}", str(binary)])

        ensure_rpath(binary, rpath_for(binary, app, frameworks))

    unresolved: list[str] = []
    for binary in processed:
        for dependency in dependencies(binary):
            if dependency.startswith(SYSTEM_PREFIXES):
                continue
            if dependency.startswith("@rpath/"):
                name = dependency[len("@rpath/") :]
                if not (frameworks / name).exists():
                    unresolved.append(f"{binary.name}: {dependency}")
            elif dependency.startswith(("@loader_path/", "@executable_path/")):
                resolved = resolve_dependency(binary, binary, dependency, app)
                if resolved is None:
                    unresolved.append(f"{binary.name}: {dependency}")
            else:
                unresolved.append(f"{binary.name}: {dependency}")
    if unresolved:
        print("Unresolved macOS bundle dependencies:", file=sys.stderr)
        for item in unresolved:
            print(f"  {item}", file=sys.stderr)
        return 1

    for binary in processed:
        subprocess.run(
            ["codesign", "--force", "--sign", "-", str(binary)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
