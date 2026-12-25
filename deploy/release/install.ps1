# The release build pins the repository, tag and SHA-256 of each executable.
& {
    $ErrorActionPreference = 'Stop'
    $repo = '@REPO@'
    $tag = '@TAG@'
    if ($PSVersionTable.PSEdition -eq 'Core' -and ($IsLinux -or $IsMacOS)) {
        $detected = if ($IsMacOS) { 'macOS' } else { 'Linux' }
        throw "$detected detected. Run the $detected installer instead: curl -fsSL https://github.com/$repo/releases/latest/download/install.sh | bash"
    }
    $arch = [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture.ToString()
    $asset = switch ($arch) {
        'X64'   { 'edgeforager-windows-x64.exe' }
        'Arm64' { 'edgeforager-windows-arm64.exe' }
        default { throw "No prebuilt EdgeForager package for Windows $arch. See docs/desktop.md to build from source." }
    }
    Write-Host "Detected Windows ($arch) - installing $asset ($tag)..."
    $hashes = @{
        'edgeforager-windows-x64.exe' = '@edgeforager-windows-x64.exe@'
        'edgeforager-windows-arm64.exe' = '@edgeforager-windows-arm64.exe@'
    }
    $dir = Join-Path $env:LOCALAPPDATA 'Programs\EdgeForager'
    $dest = Join-Path $dir 'edgeforager.exe'
    foreach ($path in @($dir, $dest)) {
        if ((Test-Path -LiteralPath $path) -and
            ((Get-Item -LiteralPath $path -Force).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "Refusing to install over a link at $path."
        }
    }
    if (Test-Path -LiteralPath $dest) {
        if (-not [IO.File]::Exists($dest)) { throw "Expected an executable at $dest." }
        $version = & $dest --version
        if ($LASTEXITCODE -or "$version" -cnotmatch '^edgeforager [0-9]+[.][0-9]+[.][0-9]+$') {
            throw "Cannot identify $dest as EdgeForager. Leaving it in place."
        }
    }
    [void][IO.Directory]::CreateDirectory($dir)
    $tmp = Join-Path $dir "$([guid]::NewGuid()).exe"
    try {
        $signedIn = $false
        if (Get-Command gh -ErrorAction SilentlyContinue) {
            # Windows PowerShell 5.1 can turn redirected native stderr into
            # a terminating error. An unauthenticated gh is optional here.
            try {
                gh auth status --hostname github.com *> $null
                $signedIn = $LASTEXITCODE -eq 0
            } catch {
                $signedIn = $false
            }
        }
        if ($signedIn) {
            gh release download $tag -R "github.com/$repo" -p $asset -O $tmp
            if ($LASTEXITCODE) { throw "Could not download $asset." }
        } else {
            Invoke-WebRequest -UseBasicParsing "https://github.com/$repo/releases/download/$tag/$asset" -OutFile $tmp
        }
        if ((Get-FileHash -LiteralPath $tmp -Algorithm SHA256).Hash -ne $hashes[$asset]) {
            throw "Invalid SHA-256 for $asset. Installation cancelled."
        }
        & $tmp live --help | Out-Null
        if ($LASTEXITCODE) { throw "Cannot run $asset on this computer." }
        $replace = [IO.File]::Exists($dest)
        # Windows can briefly keep an executable open after the smoke test.
        # Retry only sharing and lock violations, keeping the original in place.
        for ($attempt = 0; ; $attempt++) {
            try {
                if ($replace) {
                    [IO.File]::Replace($tmp, $dest, [System.Management.Automation.Language.NullString]::Value)
                } else {
                    [IO.File]::Move($tmp, $dest)
                }
                break
            } catch [IO.IOException] {
                $code = $_.Exception.GetBaseException().HResult -band 0xffff
                if ($code -notin 32, 33) { throw }
                if ($attempt -ge 20) {
                    throw 'EdgeForager is still in use. Run live stop, close other EdgeForager processes and retry.'
                }
                Start-Sleep -Milliseconds 250
            }
        }
    } finally {
        if ([IO.File]::Exists($tmp)) { [IO.File]::Delete($tmp) }
    }
    Write-Host "EdgeForager $tag installed for Windows ($arch)."
    Write-Host "Run the guided setup wizard (auto-detects your GPU and recommends a local or hosted model):"
    Write-Host '  & "$env:LOCALAPPDATA\Programs\EdgeForager\edgeforager.exe" live --setup'
}
