# Serves the desktop app with hot reload on Windows. Extra arguments go to `dx serve`.
#
# The first run builds a patched Dioxus CLI into ~/.dustbunny/dx-hot-reload. The
# released one overwrites RAX when a patch calls into the app, and `__chkstk` takes
# the stack frame size in RAX, so the app overflows its stack on the first edit.

$ErrorActionPreference = 'Stop'

$version = '0.7.10'
$sha256 = '1fcb6578719380a2094f115bbbde340c59b65d2bf1987b8ddbbb9834db6716e6'
$root = Join-Path $HOME '.dustbunny\dx-hot-reload'
$dx = Join-Path $root "$version\bin\dx.exe"

function Invoke-Checked([string]$Program, [string[]]$Arguments) {
    & $Program @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Program failed with exit code $LASTEXITCODE" }
}

function Set-StubJump([string]$Path) {
    $released = @'
                            let mut code = vec![
                                0x48, 0xB8, // movabs RAX, imm64 (move 64-bit immediate to RAX)
                            ];
                            // Append the absolute 64-bit address
                            code.extend_from_slice(&abs_addr.to_le_bytes());
                            // jmp RAX (jump to the address in RAX)
                            code.extend_from_slice(&[0xFF, 0xE0]);
'@ -replace "`r", ''
    $patched = @'
                            let mut code = vec![0xFF, 0x25, 0x00, 0x00, 0x00, 0x00]; // jmp [rip+0]
                            code.extend_from_slice(&abs_addr.to_le_bytes());
'@ -replace "`r", ''
    $source = [IO.File]::ReadAllText($Path)
    if (($source -split [regex]::Escape($released)).Count -ne 2) {
        throw "The code to patch was not found in $Path"
    }
    [IO.File]::WriteAllText($Path, $source.Replace($released, $patched))
}

function Install-PatchedDx {
    Write-Host "Building the patched Dioxus CLI $version, once. This takes a few minutes."
    $build = Join-Path $root 'build'
    if (Test-Path $build) { Remove-Item $build -Recurse -Force }
    New-Item $build -ItemType Directory -Force | Out-Null

    $archive = Join-Path $build 'dioxus-cli.crate'
    $url = "https://static.crates.io/crates/dioxus-cli/dioxus-cli-$version.crate"
    Invoke-WebRequest $url -OutFile $archive -UseBasicParsing
    if ((Get-FileHash $archive -Algorithm SHA256).Hash -ne $sha256) {
        throw "The checksum of $url does not match"
    }
    Invoke-Checked "$env:SystemRoot\System32\tar.exe" @('-xf', $archive, '-C', $build)

    $source = Join-Path $build "dioxus-cli-$version"
    Set-StubJump (Join-Path $source 'src\build\patch.rs')
    Push-Location $source
    try {
        Invoke-Checked 'cargo' @(
            'install', '--path', '.', '--locked', '--root', (Join-Path $root $version),
            '--config', 'profile.release.lto=false',
            '--config', 'profile.release.codegen-units=16',
            '--config', 'profile.release.opt-level=1'
        )
    }
    finally { Pop-Location }
    Remove-Item $build -Recurse -Force
}

if (-not (Test-Path $dx)) { Install-PatchedDx }

# shortcut: cargo's old build layout keeps the rustc command under Windows' 32,767 characters, drop it once dx reads rustc's @argument files
$optOut = '__CARGO_TEMPORARY_BUILD_DIR_NEW_LAYOUT_OPT_OUT'
$previous = [Environment]::GetEnvironmentVariable($optOut)
[Environment]::SetEnvironmentVariable($optOut, '1')
Push-Location (Split-Path $PSScriptRoot)
try {
    & $dx serve --hot-patch --desktop -p dustbunny-dev --features hot-reload @args
    $code = $LASTEXITCODE
}
finally {
    Pop-Location
    [Environment]::SetEnvironmentVariable($optOut, $previous)
}
exit $code
