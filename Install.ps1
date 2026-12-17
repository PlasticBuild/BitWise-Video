param([switch]$EnableStartup)
$ErrorActionPreference='Stop'
$install=Join-Path ([Environment]::GetFolderPath('LocalApplicationData')) 'Programs\BitWise Video'
$exe=Join-Path $install 'BitWiseVideo.exe'
if(Get-Process BitWiseVideo -ErrorAction SilentlyContinue|Where-Object {$_.Path -eq $exe}){throw "Exit BitWise Video before updating."}
New-Item -ItemType Directory -Path $install -Force | Out-Null
foreach($name in 'BitWiseVideo.exe','BitWise.ico','README.md'){
  $source=Join-Path $PSScriptRoot $name
  $target=Join-Path $install $name
  Copy-Item -LiteralPath $source -Destination $target -Force
  if((Get-FileHash -LiteralPath $source).Hash -ne (Get-FileHash -LiteralPath $target).Hash){throw "File validation failed: $name"}
}
$shell=New-Object -ComObject WScript.Shell
foreach($folder in 'DesktopDirectory','Programs'){
  $path=Join-Path ([Environment]::GetFolderPath($folder)) 'BitWise Video.lnk'
  $shortcut=$shell.CreateShortcut($path)
  if((Test-Path -LiteralPath $path) -and $shortcut.TargetPath -ne $exe){throw "Existing shortcut has a different target: $path"}
  $shortcut.TargetPath=$exe
  $shortcut.Arguments=''
  $shortcut.WorkingDirectory=$install
  $shortcut.IconLocation=(Join-Path $install 'BitWise.ico')+',0'
  $shortcut.Description='BitWise Video — local video compression and analysis'
  $shortcut.Save()
  $saved=$shell.CreateShortcut($path)
  if($saved.TargetPath -ne $exe -or !(Test-Path -LiteralPath $saved.TargetPath)){throw "Shortcut verification failed"}
  Write-Output $path
}
if($EnableStartup){
 $shortcutPath=Join-Path ([Environment]::GetFolderPath('Startup')) 'BitWiseVideo.lnk'
 $link=$shell.CreateShortcut($shortcutPath)
 if((Test-Path -LiteralPath $shortcutPath) -and $link.TargetPath -ne $exe){throw 'Existing startup entry has another target.'}
 $link.TargetPath=$exe
 $link.WorkingDirectory=$install
 $link.Arguments='--tray'
 $link.IconLocation=(Join-Path $install 'BitWise.ico')+',0'
 $link.Save()
}

