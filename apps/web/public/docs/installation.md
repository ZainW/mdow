---
title: Installation
description: Install Mdow on macOS, Windows or Linux
category: Basics
order: 2
---

# Installation

Download the latest release from the [download page](/download) or [GitHub Releases](https://github.com/ZainW/mdow/releases).

## macOS

Mdow needs an Apple Silicon Mac running macOS 15 or newer. Download `Mdow-<version>-macOS-Apple-Silicon.zip`
from the [download page](/download), unzip it, and move `Mdow.app` to Applications. It's
signed and notarized.

It is the same app as on Windows and Linux, with the Mac's menu bar and Finder. HTML files and
printing use the system's WebKit.

Upgrading from 1.17 or 1.18? The app was called `Mdow Rune.app` then. Mdow copies its settings
the first time it starts, unless it already has its own, and you can delete the old app. If you
still have the retired Swift version, choose Replace when Finder asks. The Electron version and Mdow Native beta are also retired.

## Windows

Mdow needs 64-bit Windows 10 (version 1809 or newer) or Windows 11 on an x64 PC. Download
`Mdow-<version>-Windows-x64-Setup.exe` from the [download page](/download) and run it. It
installs for your account only, so it doesn't ask for an administrator, and it replaces the
earlier Electron app if you still have it.

The installer isn't signed yet, so Windows may say it "protected your PC". Choose **More info**,
then **Run anyway**. To check the file first, compare its SHA-256 with `SHA256SUMS.txt` on the
[release](https://github.com/ZainW/mdow/releases/latest):

```powershell
Get-FileHash .\Mdow-*-Windows-x64-Setup.exe
```

To open markdown files with Mdow by default, right-click one, choose **Open with** › **Choose
another app**, pick Mdow and select **Always**. Printing and PDF export aren't on Windows yet.

To remove it, use Settings › Apps › Installed apps.

## Linux

Mdow for Linux is the same app as on the Mac, for x64, on any desktop with Wayland or X11 and
a GPU with Vulkan or OpenGL. Each release carries it as an AppImage
(`Mdow-<version>-Linux-x64.AppImage`, for glibc 2.39 or newer: Ubuntu 24.04+, Debian 13+,
Fedora 40+, Arch). Printing and PDF export aren't on Linux yet.

To run the AppImage, make it executable:

```bash
chmod +x Mdow-*-Linux-x64.AppImage
./Mdow-*-Linux-x64.AppImage
```

On [Omarchy](https://omarchy.org) it takes its colours and corners from the current theme and
follows `omarchy theme set`. Settings › Appearance › Light or Dark goes back to Mdow's own
colours.

## Updates

Mdow doesn't update itself yet. Download the new version from the [download page](/download)
when the [changelog](/changelog) shows one.
