param(
    [Parameter(Mandatory = $true)]
    [string]$DllPath,
    [Parameter(Mandatory = $true)]
    [ValidateSet("x64", "x86")]
    [string]$ExpectedArch
)

$ErrorActionPreference = "Stop"
$resolved = Resolve-Path $DllPath
$bytes = [System.IO.File]::ReadAllBytes($resolved)

$peOff = [BitConverter]::ToInt32($bytes, 0x3C)
$machine = [BitConverter]::ToUInt16($bytes, $peOff + 4)
$numSec = [BitConverter]::ToUInt16($bytes, $peOff + 6)
$optSize = [BitConverter]::ToUInt16($bytes, $peOff + 20)
$optOff = $peOff + 24
$magic = [BitConverter]::ToUInt16($bytes, $optOff)

$expectedMachine = if ($ExpectedArch -eq "x64") { 0x8664 } else { 0x014C }
$expectedMagic = if ($ExpectedArch -eq "x64") { 0x020B } else { 0x010B }

if ($machine -ne $expectedMachine -or $magic -ne $expectedMagic) {
    throw ("Architecture mismatch for {0}: machine=0x{1:X4} (expected 0x{2:X4}), magic=0x{3:X4} (expected 0x{4:X4})" -f $resolved, $machine, $expectedMachine, $magic, $expectedMagic)
}

$ddOff = if ($magic -eq 0x020B) { $optOff + 112 } else { $optOff + 96 }
$secOff = $optOff + $optSize
$sections = @()
for ($i = 0; $i -lt $numSec; $i++) {
    $s = $secOff + $i * 40
    $sections += [PSCustomObject]@{
        VAddr   = [BitConverter]::ToUInt32($bytes, $s + 12)
        VSize   = [BitConverter]::ToUInt32($bytes, $s + 8)
        RawPtr  = [BitConverter]::ToUInt32($bytes, $s + 20)
        RawSize = [BitConverter]::ToUInt32($bytes, $s + 16)
    }
}

function RvaToOff($rva) {
    foreach ($sec in $sections) {
        $span = [Math]::Max($sec.VSize, $sec.RawSize)
        if ($rva -ge $sec.VAddr -and $rva -lt ($sec.VAddr + $span)) {
            return $sec.RawPtr + ($rva - $sec.VAddr)
        }
    }
    throw "Failed to map RVA $rva"
}

function ReadCString($off) {
    $end = $off
    while ($bytes[$end] -ne 0) { $end++ }
    return [System.Text.Encoding]::ASCII.GetString($bytes, $off, $end - $off)
}

$expOff = RvaToOff ([BitConverter]::ToUInt32($bytes, $ddOff))
$numNames = [BitConverter]::ToUInt32($bytes, $expOff + 24)
$namesOff = RvaToOff ([BitConverter]::ToUInt32($bytes, $expOff + 32))

$actualExports = @()
for ($i = 0; $i -lt $numNames; $i++) {
    $nrva = [BitConverter]::ToUInt32($bytes, $namesOff + $i * 4)
    $actualExports += ReadCString (RvaToOff $nrva)
}

$expectedExports = @(
    "bridge_bound_port",
    "bridge_client_count",
    "bridge_get_subscribed_symbols",
    "bridge_is_running",
    "bridge_poll_cmd",
    "bridge_poll_cmd_wait",
    "bridge_push_tick",
    "bridge_reply_rates",
    "bridge_send_error",
    "bridge_send_reply",
    "bridge_set_high_res_timer",
    "bridge_start",
    "bridge_stop",
    "bridge_subscriptions_version"
)

$actualSorted = $actualExports | Sort-Object
$expectedSorted = $expectedExports | Sort-Object
if (($actualSorted -join ",") -ne ($expectedSorted -join ",")) {
    throw ("Export mismatch!`nExpected ({0}): {1}`nActual ({2}): {3}" -f $expectedSorted.Count, ($expectedSorted -join ", "), $actualSorted.Count, ($actualSorted -join ", "))
}

$impOff = RvaToOff ([BitConverter]::ToUInt32($bytes, $ddOff + 8))
$imports = @()
$pos = $impOff
while ($true) {
    $nameRva = [BitConverter]::ToUInt32($bytes, $pos + 12)
    if ($nameRva -eq 0) { break }
    $imports += ReadCString (RvaToOff $nameRva)
    $pos += 20
}

$forbidden = $imports | Where-Object { $_ -match "^(vcruntime|msvcp|ucrtbase|libgcc|libstdc\+\+|libwinpthread)" }
if ($forbidden) {
    throw ("Non-standalone runtime DLL dependency detected: {0}" -f ($forbidden -join ", "))
}

Write-Output ("PASS [{0}]: {1} ({2:N1} KB) | {3} exact undecorated exports | standalone imports: {4}" -f $ExpectedArch, $resolved.Path, ($bytes.Length / 1024.0), $actualSorted.Count, (($imports | Sort-Object -Unique) -join ", "))
