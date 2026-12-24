# Install

Querywell supports Windows. Linux and macOS are not supported yet.

Download the file for your system from the [releases page](https://github.com/fabwaseem/querywell/releases).

The files are not signed, because signing certificates cost money each year. Your system therefore cannot tell you who made them, and warns you. Check the download first.

## Check your download

Each release has a `SHA256SUMS.txt`. The line for your file must match what your computer calculates.

Windows, in PowerShell:

```powershell
Get-FileHash .\Querywell_0.1.0_x64-setup.exe
```

## Windows

1. Open the setup file.
2. If "Windows protected your PC" appears, press **More info**, then **Run anyway**.
3. Querywell installs for your account only and needs no administrator rights.

Windows 10 (22H2) or 11 is needed. The setup downloads Microsoft's WebView2 if it is missing.

## Update

There is no automatic update and no update check. Install the newer version over the old one. Your connections, history and saved changes stay.

## Remove

Uninstall it as usual. Your data stays in the folder shown under **Settings, Your data**. Delete your connections in Querywell first, so that their passwords leave the keychain too, then delete that folder.
