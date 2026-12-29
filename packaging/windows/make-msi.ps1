param(
    [Parameter(Mandatory = $true)][string]$SourceDir,
    [Parameter(Mandatory = $true)][string]$Version,
    [Parameter(Mandatory = $true)][string]$Output
)

$ErrorActionPreference = 'Stop'

$source = (Resolve-Path -LiteralPath $SourceDir).Path.TrimEnd('\')
$outputPath = [IO.Path]::GetFullPath($Output)
$buildDir = Join-Path (Get-Location) 'build/wix'
$wxsPath = Join-Path $buildDir 'stitchhub.wxs'
$iconPath = (Resolve-Path -LiteralPath 'data/icons/io.github.stitchhub.StitchHub.ico').Path
$msiVersion = ($Version -split '-')[0]

New-Item -ItemType Directory -Force -Path $buildDir | Out-Null
New-Item -ItemType Directory -Force -Path (Split-Path $outputPath) | Out-Null

function Escape-Xml([string]$value) {
    return [System.Security.SecurityElement]::Escape($value)
}

function Get-DeterministicGuid([string]$value) {
    $md5 = [System.Security.Cryptography.MD5]::Create()
    try {
        $hash = $md5.ComputeHash([Text.Encoding]::UTF8.GetBytes($value))
    }
    finally {
        $md5.Dispose()
    }
    return ([Guid]::new($hash)).ToString().ToUpperInvariant()
}

$upgradeGuid = Get-DeterministicGuid 'io.github.stitchhub.StitchHub:upgrade-code'
$shortcutGuid = Get-DeterministicGuid 'io.github.stitchhub.StitchHub:start-menu'

$directoryIds = @{ '.' = 'INSTALLFOLDER' }
$directories = Get-ChildItem -LiteralPath $source -Directory -Recurse | Sort-Object FullName
$dirIndex = 0
foreach ($directory in $directories) {
    $relative = [IO.Path]::GetRelativePath($source, $directory.FullName).Replace('\', '/')
    $directoryIds[$relative] = "DIR_$dirIndex"
    $dirIndex++
}

function Add-ChildDirectories([IO.DirectoryInfo]$directory, [string]$relative, [string]$indent) {
    $children = Get-ChildItem -LiteralPath $directory.FullName -Directory | Sort-Object Name
    foreach ($child in $children) {
        $childRelative = if ($relative -ne '.') { "$relative/$($child.Name)" } else { $child.Name }
        $id = $directoryIds[$childRelative]
        [void]$directoryXml.AppendLine("$indent<Directory Id=`"$id`" Name=`"$(Escape-Xml $child.Name)`">")
        Add-ChildDirectories $child $childRelative "$indent  "
        [void]$directoryXml.AppendLine("$indent</Directory>")
    }
}

$directoryXml = [System.Text.StringBuilder]::new()
Add-ChildDirectories ([IO.DirectoryInfo]$source) '.' '        '

$componentXml = [System.Text.StringBuilder]::new()
$componentRefs = [System.Collections.Generic.List[string]]::new()
$fileIndex = 0
foreach ($file in (Get-ChildItem -LiteralPath $source -File -Recurse | Sort-Object FullName)) {
    $relative = [IO.Path]::GetRelativePath($source, $file.FullName).Replace('\', '/')
    $directoryRelative = [IO.Path]::GetDirectoryName($relative.Replace('/', '\'))
    if ([string]::IsNullOrEmpty($directoryRelative)) {
        $directoryRelative = '.'
    }
    $directoryRelative = $directoryRelative.Replace('\', '/')
    $directoryId = $directoryIds[$directoryRelative]
    if (-not $directoryId) {
        throw "No directory mapping for $directoryRelative"
    }
    $componentId = "C_$fileIndex"
    $fileId = "F_$fileIndex"
    $guid = Get-DeterministicGuid "file:$relative"
    [void]$componentXml.AppendLine("      <Component Id=`"$componentId`" Directory=`"$directoryId`" Guid=`"$guid`">")
    [void]$componentXml.AppendLine("        <File Id=`"$fileId`" Source=`"$(Escape-Xml $file.FullName)`" KeyPath=`"yes`" />")
    [void]$componentXml.AppendLine('      </Component>')
    $componentRefs.Add($componentId)
    $fileIndex++
}

if ($fileIndex -eq 0) {
    throw "No files found in $source"
}

$wxs = [System.Text.StringBuilder]::new()
[void]$wxs.AppendLine('<?xml version="1.0" encoding="UTF-8"?>')
[void]$wxs.AppendLine('<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">')
[void]$wxs.AppendLine("  <Package Name=`"StitchHub`" Manufacturer=`"StitchHub`" Version=`"$(Escape-Xml $msiVersion)`" UpgradeCode=`"$upgradeGuid`" Language=`"1033`" Scope=`"perMachine`">")
[void]$wxs.AppendLine('    <MajorUpgrade DowngradeErrorMessage="A newer version of StitchHub is already installed." />')
[void]$wxs.AppendLine('    <MediaTemplate EmbedCab="yes" />')
[void]$wxs.AppendLine("    <Icon Id=`"StitchHubIcon`" SourceFile=`"$(Escape-Xml $iconPath)`" />")
[void]$wxs.AppendLine('    <StandardDirectory Id="ProgramFiles64Folder">')
[void]$wxs.AppendLine('      <Directory Id="INSTALLFOLDER" Name="StitchHub">')
[void]$wxs.Append($directoryXml.ToString())
[void]$wxs.AppendLine('      </Directory>')
[void]$wxs.AppendLine('    </StandardDirectory>')
[void]$wxs.AppendLine('    <DirectoryRef Id="ProgramMenuFolder">')
[void]$wxs.AppendLine("      <Component Id=`"StartMenuShortcut`" Guid=`"$shortcutGuid`">")
[void]$wxs.AppendLine('        <Shortcut Id="StartMenuShortcut" Name="StitchHub" Description="Manage, preview and transfer embroidery designs" Target="[INSTALLFOLDER]stitchhub.exe" WorkingDirectory="INSTALLFOLDER" Icon="StitchHubIcon" />')
[void]$wxs.AppendLine('        <RegistryValue Root="HKLM" Key="Software\StitchHub" Name="StartMenuShortcut" Type="integer" Value="1" KeyPath="yes" />')
[void]$wxs.AppendLine('      </Component>')
[void]$wxs.AppendLine('    </DirectoryRef>')
[void]$wxs.AppendLine('    <ComponentGroup Id="ProductComponents">')
[void]$wxs.Append($componentXml.ToString())
[void]$wxs.AppendLine('    </ComponentGroup>')
[void]$wxs.AppendLine('    <Feature Id="MainFeature" Title="StitchHub" Level="1">')
[void]$wxs.AppendLine('      <ComponentGroupRef Id="ProductComponents" />')
[void]$wxs.AppendLine('      <ComponentRef Id="StartMenuShortcut" />')
[void]$wxs.AppendLine('    </Feature>')
[void]$wxs.AppendLine('  </Package>')
[void]$wxs.AppendLine('</Wix>')

Set-Content -LiteralPath $wxsPath -Value $wxs.ToString() -Encoding utf8

& wix build -arch x64 -o $outputPath $wxsPath
if ($LASTEXITCODE -ne 0) {
    throw "wix build failed with exit code $LASTEXITCODE"
}
