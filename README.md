# LocalType

<p align="center">
  <img src="public/icon-tauri.png" width="128" height="128" alt="LocalType Icon" />
  <br />
  <img src="https://img.shields.io/badge/Flutter-02569B?style=for-the-badge&logo=flutter&logoColor=white" />
  <img src="https://img.shields.io/badge/Tauri-24C8DB?style=for-the-badge&logo=tauri&logoColor=white" />
  <img src="https://img.shields.io/badge/Rust-000000?style=for-the-badge&logo=rust&logoColor=white" />
</p>


**LocalType** 是一款跨设备输入增强工具，旨在将手机变为电脑的“第二键盘”。通过局域网连接，您可以在手机上舒适地输入长文本，并一键将其输入到电脑端。

希望能帮助到不习惯、不喜欢、不舒服电脑打字的大家，欢迎大家使用！！

> [!IMPORTANT]
> **🎉 iOS 版现已发布！仓库：[VenenoSix24/localtype-ios](https://github.com/VenenoSix24/localtype-ios)**

<p>
  <img src="public/LocalType-Hero.png" alt="LocalType Hero" />
</p>


## 功能亮点

- **无线输入**：手机打字，电脑实时接收，不占用剪贴板。
- **发送模式**：类似微信、TG 的聊天流输入，支持已发送文本复制、编辑、再次发送。
- **快捷短语库**：自定义常用文本，实现高频内容一键输入。
- **界面设计**：移动端基于 Material 3 规范，支持莫奈动态取色；桌面端采用现代磨砂玻璃视觉风格。
- **外观自定义**：深色模式、多种全局配色、气泡样式、页面过渡动画、字体选择，自由 DIY。
- **安全配对**：6 位配对码验证连接。


## 下载安装

> 最新版本：桌面端 & Android **v1.3.0** ｜ iOS **v1.1.0**（[查看全部历史版本](https://github.com/VenenoSix24/localtype/releases)）

### 桌面端

| 平台 | 架构 / 说明 | 下载地址 |
|---|---|---|
| **Windows** | 64 位 | [EXE 安装包](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-windows-x64-setup.exe) ｜ [MSI 安装包](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-windows-x64.msi) |
| **Windows** | 32 位 | [EXE 安装包](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-windows-x86-setup.exe) ｜ [MSI 安装包](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-windows-x86.msi) |
| **macOS** | Apple Silicon | [DMG 安装包](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-darwin-aarch64.dmg) |
| **macOS** | Intel 芯片 | [DMG 安装包](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-darwin-x64.dmg) |
| **Linux** | x86_64 | [AppImage](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-linux-amd64.AppImage) ｜ [DEB（Ubuntu/Debian）](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-linux-amd64.deb) ｜ [RPM（Fedora/RHEL）](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-linux-x86_64.rpm) |

### 移动端

| 平台 | 架构 / 说明 | 下载地址 |
|---|---|---|
| **Android** | 64 位 ARM（绝大多数手机，推荐） | [arm64-v8a APK](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-arm64-v8a-release.apk) |
| **Android** | 32 位 ARM（老旧机型） | [armeabi-v7a APK](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-armeabi-v7a-release.apk) |
| **Android** | x86_64（模拟器 / 平板） | [x86_64 APK](https://github.com/VenenoSix24/localtype/releases/download/v1.3.0/LocalType-1.3.0-x86_64-release.apk) |
| **iOS** | iOS 26+（需自签 / 侧载安装） | [LocalType.ipa](https://github.com/VenenoSix24/localtype-ios/releases/download/v1.1.0/LocalType-v1.1.0.ipa)（[iOS 仓库](https://github.com/VenenoSix24/localtype-ios/releases/latest)） |

## 从源代码编译

如果您希望自行构建项目，请确保已安装 `Rust`, `Node.js` 和 `Flutter SDK`。

#### 桌面端

```bash
cd localtype_desktop
npm install
npm run tauri build
```

#### 移动端

```bash
cd localtype_flutter
flutter pub get
flutter build apk
```


## 使用提示

1. **同网环境**：确保手机和电脑连接在同一个 Wi-Fi 或局域网内。
2. **首次配对**：在桌面端开启服务后，查看显示的 6 位配对码，并在手机端输入即可完成连接。
3. **输入模式**：默认使用 `Unicode` 模式，不占用剪贴板。

## 致谢

感谢 [LINUX DO 社区](https://linux.do/) 。

## 许可协议

本项目基于 **AGPL-3.0** 许可协议开源。
