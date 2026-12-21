---
title: Installation
description: Install Mdow on macOS or Linux
category: Basics
order: 2
---

# Installation

Download the latest release from the [download page](/download) or [GitHub Releases](https://github.com/ZainW/mdow/releases).

## macOS

Mdow needs an Apple Silicon Mac running macOS 15 or newer. Download `Mdow-<version>.zip`
from the [download page](/download), unzip it, and move `Mdow.app` to Applications. It's
signed and notarized.

It is the same app as Mdow for Linux, with the Mac's menu bar and Finder. HTML files and
printing use the system's WebKit.

Upgrading from 1.17 or 1.18? The app was called `Mdow Rune.app` then. Mdow copies its settings
the first time it starts, unless it already has its own, and you can delete the old app. If you
still have the retired Swift version, choose Replace when Finder asks. The Electron version and Mdow Native beta are also retired.

## Linux

Mdow for Linux is the same app as on the Mac, for x64, on any desktop with Wayland or X11 and
a GPU with Vulkan or OpenGL. Each release carries it as an AppImage
(`Mdow-<version>-x86_64.AppImage`, for glibc 2.39 or newer: Ubuntu 24.04+, Debian 13+,
Fedora 40+, Arch). Printing and PDF export aren't on Linux yet.

To run the AppImage, make it executable:

```bash
chmod +x Mdow-*-x86_64.AppImage
./Mdow-*-x86_64.AppImage
```

On [Omarchy](https://omarchy.org) it takes its colours and corners from the current theme and
follows `omarchy theme set`. Settings › Appearance › Light or Dark goes back to Mdow's own
colours.

## Windows

Mdow is no longer built for Windows. Copies of the earlier Electron app keep working but no
longer get updates.

## Updates

Mdow doesn't update itself yet. Download the new version from the [download page](/download)
when the [changelog](/changelog) shows one.
