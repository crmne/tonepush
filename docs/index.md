---
layout: home
title: TonePush Editor
markdown_styles: false
description: Edit, back up and organise presets on your HX Stomp, Helix or StompStation PRO. Free and open source, on Linux, macOS and Windows.
seo:
  title: "TonePush: free HX Edit alternative for HX Stomp and Helix"
  full_title: true
  share_title: "TonePush: your pedals, one editor"
  share_description: Edit, back up and organise presets on your HX Stomp, Helix or StompStation PRO, on Linux, macOS and Windows. Free and open source.
  image:
    path: /assets/images/social-card.png
    alt: "TonePush editing a preset on an HX Stomp, with the tone library along the bottom"
    width: 1200
    height: 630
permalink: /
hero:
  logo: {src: /assets/images/logo.svg, alt: "", width: 64, height: 64, size: 64}
  name: "TonePush:"
  text: "your pedals, one editor."
  tagline: Edit, back up and organise the presets on your Line 6 HX pedal or Sonulab StompStation PRO, on Linux, macOS or Windows. Free and open source.
  download:
    text: Download TonePush
    link: /download/
    macos: https://github.com/crmne/tonepush/releases/download/v{version}/tonepush-v{version}-macos-universal.dmg
    windows: https://github.com/crmne/tonepush/releases/download/v{version}/tonepush-v{version}-x86_64-pc-windows-msvc.msi
    windows_arm: https://github.com/crmne/tonepush/releases/download/v{version}/tonepush-v{version}-aarch64-pc-windows-msvc.msi
    linux: /download/#linux
    linux_command: curl -fsSL https://docs.tonepush.rocks/install | sh
    other: {text: All downloads, link: /download/}
  actions:
    - star: true
    - sponsor: true
  note: Built with [fastframe](https://fastframe.dev).
---

{::nomarkdown}
{% include tonepush/home.html %}
{:/nomarkdown}
