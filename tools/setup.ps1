# Downloads what is too big for Git: the Moonshine library and the Medium speech model.
# Run once from the project folder, before the first build.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot)

# Downloads $Url to $Path unless a correct copy is there. Stops if the SHA-256 does not match.
function Get-Checked($Url, $Path, $Sha256) {
    if ((Test-Path $Path) -and (Get-FileHash $Path).Hash -eq $Sha256) { return }
    New-Item -ItemType Directory -Force (Split-Path $Path) | Out-Null
    Write-Host "Downloading $(Split-Path $Path -Leaf)"
    curl.exe -fL --retry 3 -o $Path $Url
    if ($LASTEXITCODE -ne 0) { throw "Download failed: $Url" }
    if ((Get-FileHash $Path).Hash -ne $Sha256) { Remove-Item $Path; throw "Wrong checksum: $Url" }
}

$archive = 'vendor\moonshine.tar.gz'
Get-Checked 'https://github.com/moonshine-ai/moonshine/releases/download/v0.1.6/moonshine-voice-windows-x86_64.tar.gz' `
    $archive '9e33fa88c1dd627314072ffe005af94888515c534cc599617462bc72ed3770f3'
if (-not (Test-Path 'vendor\moonshine\lib\moonshine.lib')) {
    New-Item -ItemType Directory -Force 'vendor\moonshine' | Out-Null
    # Windows' own tar: another one on the PATH may not understand drive letters.
    & "$env:SystemRoot\System32\tar.exe" -xzf $archive -C 'vendor\moonshine' --strip-components=1
    if ($LASTEXITCODE -ne 0) { throw 'Could not unpack the Moonshine library.' }
}

$model = [ordered]@{
    'adapter.ort' = 'cbc25da09b781d3c7e4519fe7e7869d47caa6659e73b7d6f3dcc00613a5947af'
    'cross_kv.ort' = '5a93856515ee2ba577ab968f1238a55b84e6d4cc55b005f7d82d618d7b2db0fc'
    'decoder_kv.ort' = '83916c35fe11999ab1034cbc840602268b4f054282d4d7e0376ff2e55dcd4810'
    'encoder.ort' = '29ceb7c83876b44a2c47200f5f864c602e4a91d80fd8a09b17246b5b64f2341d'
    'frontend.model.ort' = '70d3b8de94e3b8e3b81b0fbb019e32a67d3eb40a174292e0db2e3536bdd833ba'
    'frontend.weights.ort' = '627934b415c8db6f275a14e59ff419436b27279e00bbc8ea30a274973dfc6dec'
    'streaming_config.json' = '28e83b7a28e91472692a035e0dae3116422ae43aeb2bef5ed822c44ce89b88af'
    'tokenizer.bin' = '6884b35fd6377d4c4d32336a0bc152f36b64d1e45b6503683cdc238250a8472d'
}
foreach ($file in $model.Keys) {
    Get-Checked "https://download.moonshine.ai/model/medium-streaming-en/quantized_26_11_02/$file" `
        "models\medium-streaming-en\$file" $model[$file]
}

# Microsoft's C++ runtime, which a new computer may not have. The installer ships these files.
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
$vs = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
$runtime = Get-ChildItem "$vs\VC\Redist\MSVC\*\x64\Microsoft.VC*.CRT" | Sort-Object FullName | Select-Object -Last 1
if (-not $runtime) { throw 'Install the Visual Studio C++ Build Tools first.' }
New-Item -ItemType Directory -Force 'vendor\vcruntime' | Out-Null
foreach ($dll in 'msvcp140.dll', 'msvcp140_1.dll', 'vcruntime140.dll', 'vcruntime140_1.dll') {
    Copy-Item (Join-Path $runtime.FullName $dll) 'vendor\vcruntime'
}
Write-Host 'Ready to build.'
