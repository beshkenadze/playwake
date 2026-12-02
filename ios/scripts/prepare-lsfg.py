#!/usr/bin/env python3
"""Prepare private Playwake LSFG kernels from the user's Lossless.dll on a Mac."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory


SCRIPTS = Path(__file__).resolve().parent
TARGETS = {
    "iphoneos": ("iphoneos", "-mios-version-min=17.0"),
    "maccatalyst": ("macosx", "-target", "air64-apple-ios17.0-macabi"),
}


def run(*arguments):
    result = subprocess.run(arguments, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)
    if result.returncode:
        raise ValueError(f"{arguments[0]} failed: {result.stderr.strip()}")
    return result.stdout


def compile_shader(shader):
    identifier = shader.stem
    disassembly = run("spirv-dis", shader)
    group = re.search(r"\bLocalSize (\d+) (\d+) (\d+)", disassembly)
    if group is None:
        group = re.search(r"\bLocalSizeId %uint_(\d+) %uint_(\d+) %uint_(\d+)", disassembly)
    if group is None:
        raise ValueError(f"Could not read LSFG shader {identifier}'s threadgroup size")
    size = [int(value) for value in group.groups()]

    for platform, (sdk, *target) in TARGETS.items():
        platform_flags = ["--msl-ios"] if platform == "iphoneos" else []
        source = run("spirv-cross", shader, "--msl", "--msl-version", "30000", "--msl-decoration-binding",
                     "--rename-entry-point", "main", f"lsfg_{identifier}", "comp", *platform_flags)
        # SPIRV-Cross may reference this builtin for a LocalSizeId without declaring it.
        if "gl_WorkGroupSize" in source and "gl_WorkGroupSize =" not in source:
            xyz = ", ".join(f"{dimension}u" for dimension in size)
            source = source.replace("using namespace metal;",
                                    f"using namespace metal;\nconstant uint3 gl_WorkGroupSize = uint3({xyz});", 1)
        source = source.replace("[[clang::optnone]] ", "")
        # Convert the Vulkan argument range to the indices used by LSFGCore.
        for kind, base in (("sampler", 16), ("texture", 32)):
            source = re.sub(rf"\[\[{kind}\((\d+)\)\]\]",
                            lambda binding: f"[[{kind}({int(binding[1]) - base if int(binding[1]) >= base else binding[1]})]]",
                            source)

        msl = shader.with_suffix(f".{platform}.metal")
        msl.write_text(source, encoding="utf-8")
        run("xcrun", "--sdk", sdk, "metal", *target, "-std=metal3.0", "-O3", "-c", msl,
            "-o", shader.with_suffix(f".{platform}.air"))
    return identifier, size


def prepare(dll, output):
    for tool in ("xcrun", "spirv-cross", "spirv-dis"):
        if shutil.which(tool) is None:
            raise ValueError(f"{tool} is required (Xcode, spirv-cross and spirv-tools)")
    if output.exists():
        raise ValueError(f"Output file already exists: {output}")
    if output.suffix != ".playwake-lsfg":
        raise ValueError("The output filename must end in .playwake-lsfg")
    with TemporaryDirectory(prefix="playwake-lsfg-") as temporary:
        directory = Path(temporary)
        tool = directory / "dump-lsfg"
        core = SCRIPTS.parent / "PlaywakeIOS" / "Media" / "LSFG"
        run("xcrun", "--sdk", "macosx", "swiftc", "-O", "-module-cache-path", directory / "swift-cache",
            SCRIPTS / "lsfg" / "Dump.swift", SCRIPTS / "lsfg" / "ByteReader.swift",
            SCRIPTS / "lsfg" / "PEResources.swift", core / "LSFG31.swift", core / "LSFGPack.swift", "-o", tool)
        run(tool, dll, directory)
        shaders = sorted(directory.glob("*.spv"))
        print(f"Compiling {len(shaders)} LSFG kernels for Mac and iPhone/iPad…", flush=True)
        with ThreadPoolExecutor(max_workers=min(os.cpu_count() or 1, 4)) as workers:
            groups = dict(workers.map(compile_shader, shaders))
        libraries = {}
        for platform, (sdk, *_) in TARGETS.items():
            library = directory / f"{platform}.metallib"
            run("xcrun", "--sdk", sdk, "metallib", *sorted(directory.glob(f"*.{platform}.air")), "-o", library)
            libraries[platform] = library.read_bytes()
        package = plistlib.dumps({"version": 1, "libraries": libraries, "groups": groups}, fmt=plistlib.FMT_BINARY)
        with output.open("xb") as file:
            file.write(package)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("dll", type=Path, help="Lossless.dll from your Steam installation")
    parser.add_argument("output", type=Path, help="Output .playwake-lsfg file")
    options = parser.parse_args()
    try:
        prepare(options.dll.resolve(strict=True), options.output)
    except (OSError, ValueError) as error:
        sys.exit(f"Could not prepare LSFG: {error}")
    print(options.output.resolve())


if __name__ == "__main__":
    main()
