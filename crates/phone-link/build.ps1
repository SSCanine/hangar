# Builds the phone link's WebAssembly into docs/phone/pkg (the page GitHub Pages serves).
#
# Needs, once:
#   rustup target add wasm32-unknown-unknown
#   cargo install wasm-bindgen-cli --version 0.2.130   (must match the wasm-bindgen in Cargo.lock)
#   a C compiler that targets wasm32 for the `ring` crate: clang from LLVM on PATH, or set
#   CC_wasm32_unknown_unknown / AR_wasm32_unknown_unknown to one.
#
# Local folder names are mapped away so none end up inside the published file.
$ErrorActionPreference = "Stop"
$here = Split-Path -Parent $MyInvocation.MyCommand.Path
$repo = (Resolve-Path "$here\..\..").Path
$sysroot = (& rustc --print sysroot).Trim()
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE ".cargo" }

$flags = @(
  '--cfg', 'getrandom_backend="wasm_js"',
  "--remap-path-prefix=$cargoHome=/cargo",
  "--remap-path-prefix=$sysroot=/rust",
  "--remap-path-prefix=$repo=/hangar",
  "--remap-path-prefix=$($repo.Replace('\', '/'))=/hangar",
  "--remap-path-prefix=$($env:USERPROFILE)=/home"
)
$env:RUSTFLAGS = $flags -join ' '
Push-Location $here
try {
  cargo build --target wasm32-unknown-unknown --release
  if ($LASTEXITCODE -ne 0) { throw "cargo build failed" }
  $target = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $here "target" }
  wasm-bindgen --target web --no-typescript --remove-name-section --remove-producers-section --out-dir "$repo\docs\phone\pkg" "$target\wasm32-unknown-unknown\release\phone_link.wasm"
  if ($LASTEXITCODE -ne 0) { throw "wasm-bindgen failed" }
} finally {
  Pop-Location
}

# Refuse to leave a build that still names this PC's folders or user.
$user = [Environment]::UserName
$bad = @($env:USERPROFILE, $cargoHome, $sysroot, $repo, "\Users\$user", "/Users/$user") | Where-Object { $_ }
foreach ($f in Get-ChildItem "$repo\docs\phone\pkg" -File) {
  $text = [System.Text.Encoding]::Latin1.GetString([System.IO.File]::ReadAllBytes($f.FullName))
  foreach ($b in $bad) {
    if ($text.Contains($b) -or $text.Contains($b.Replace('\', '/'))) { throw "$($f.Name) contains a local path ($b). Not publishing it." }
  }
}
Write-Host "Built docs\phone\pkg"
