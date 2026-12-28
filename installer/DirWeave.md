# DirWeave 1.4.4 · Windows x64

DirWeave 是 Mr.聽風 基于 Arke 0.14.0 修改的分支。默认经典双窗格。沿用 [AGPL-3.0-only](../LICENSE)，原始声明及修改记录见 [NOTICE](../NOTICE)。[版本记录](../CHANGELOG.zh-CN.md) · [GitHub Releases](https://github.com/michaelwoooo/DirWeave/releases)

## 安装与更新

- 安装版：运行 `DirWeave-1.4.4-x64-Setup.exe`，适用于 Windows 10 1809 及以上 x64 系统。首次可浏览或输入当前用户可写的本地硬盘空目录（最长 210 个字符），默认 `%LOCALAPPDATA%\Programs\DirWeave`。更新和修复使用原安装位置；如需更换，先退出并卸载后再安装。设置、会话和缓存位于 `%LOCALAPPDATA%\DirWeave`。卸载保留个人设置。仅在用户主动开启时接管文件夹、桌面「此电脑」和 Win+E，或创建登录启动快捷方式，不安装搜索服务。
- 便携版：将 `DirWeave-1.4.4-x64-Portable.exe` 放在可写的独立目录，保留同目录的 `DirWeave.data`，不要放入安装版目录。两版数据分开。跨版本类型迁移可在“设置 → 常规 → 备份设置”导出再导入，不包括标签页、窗口位置、最近访问的文件夹、分类导航、搜索收藏和纸文件夹。
- **Beta 1 和 V6.6 未启用联网更新，第一次需手动升级。** 先从托盘右键菜单退出，再覆盖安装或替换便携 EXE。关闭最后一个窗口默认会留在后台。之后在经典模式下按 F9，进入「功能 → 检查更新」即可立即检查、关闭或开启自动更新。
- 正式版默认启动约 15 秒后及运行期间每小时检查 GitHub Releases。只选严格高于当前版本的 `v主.次.补丁` 正式发布，跳过未完成的附件、草稿和预发布。计费网络推迟后台下载。签名校验通过后可立即重启，或在正常退出时应用。安装版只取 Setup，便携版只取 Portable。文件操作进行中不会强制退出。
- GitHub API 限流或网络不可用时，稍后重试。安装版更新时请关闭其他实例；安装文件占用或更新失败时，可重新运行完整安装包。降级会被阻止，同版本允许修复。

### 插件

「插件 → 插件管理器」管理 Everything 搜索与双窗格对比。Everything 插件默认开启，全局搜索需另行开启，升级沿用已保存的选择；导入设置备份不会安装插件或改变本机程序绑定。移动便携版后请重新检查对比程序路径。内置 DirWeave Text 可只读对比 UTF-8 文件。安装版和便携版都内置 WinMerge 2.16.60.2，按 Ctrl+Alt+D 可直接离线对比文件和文件夹。Beyond Compare 和 Everything 需要单独安装，详见[插件指南](../docs/plugins/README.md)。

### 当前用户的 Windows 集成

安装版在「设置 → 集成」选择是否用 DirWeave 打开文件夹、是否接收 Win+E。在「设置 → 常规」选择是否登录后在后台启动。默认均关闭。旧版灰色的已开启值不会直接生效。便携版不注册这些功能。

- 登录启动使用当前用户「启动」目录中的 `DirWeave.lnk`，目标为所选安装目录内的 `DirWeave.exe --background`。关闭或卸载仅移除指向本程序的快捷方式。
- 接管使用 `HKEY_CURRENT_USER\Software\Classes` 的文件夹动词及独立 COM 类。原值先备份到 `%LOCALAPPDATA%\DirWeave\dirweave-shell.json`。不要在接管期间删除备份或移动程序。停用时还原，之后被其他程序修改的值不覆盖。无需管理员权限，不写机器级注册表。
- 「接管桌面『此电脑』」默认关闭，与 Win+E 分开设置。双击系统「此电脑」图标会打开 DirWeave 主页，其他直接打开此电脑的外壳请求也可能使用此设置。
- 「此电脑」和 Win+E 都会启用文件夹接管和后台运行。Windows 绕过文件夹处理器时仅在运行期间处理 Win+E，部分任务栏图标仍直接打开资源管理器。关闭文件夹接管或后台运行会同时关闭「此电脑」和 Win+E 接管。
- 需要手动恢复时，从托盘完全退出，用安装目录的 `DirWeave.exe` 加 `--restore-explorer` 参数运行。卸载会先恢复处理方式和清理登录启动，出错时保留程序供修复。

## 构建与发布

Windows x64，使用 `rust-toolchain.toml` 指定的 Rust MSVC 工具链、Visual Studio C++ 桌面工作负载、Windows SDK、NSIS 3.11 Unicode（简体中文）、Git、Python 3.11+ 和 PowerShell。仓库根目录首次构建先取依赖：

```powershell
cargo fetch --locked
```

打包脚本通过 `installer/winmerge.py` 在构建时获取固定版本的官方 WinMerge x64 包和完整源码，按 SHA-256 校验。离线打包可先在 `target/winmerge/2.16.60.2/` 放入这两个官方文件。普通开发构建不下载第三方程序。

仅构建应用和安装程序，不签发更新：

```powershell
.\installer\build-dirweave.ps1 -OutputDir .\target\distribution
```

如 NSIS 不在默认位置，用 `-MakeNsis` 指定 `makensis.exe`。安装版与便携版用同一程序，安装器生成的 `Uninstall-DirWeave.exe` 用来区分数据目录。稳定构建要求存在正确的 `installer/dirweave.pub`。开发验证可使用默认的 `cargo build --locked -p arke-app --features standalone`，不启用联网更新。

### 维护者

- 唯一信任根为仓库中的 `installer/dirweave.pub`。`tools/xtask/examples/dirweave_sign.rs` 提供 `init` 和 `sign`；仅在新发行身份建立时生成一次，不要为新版重新生成密钥。私钥保存在维护者 Windows 用户目录的 `.dirweave-release\update-key.dpapi`，由当前用户 DPAPI 加密。不要提交或分发它。备份时须包含可恢复的 Windows 用户密钥环境，仅复制此文件到新用户或重装后的系统通常无法解密。丢失密钥可能迫使现有用户手动安装新版本。
- 在 `crates/app/Cargo.toml` 与 `Cargo.lock` 中同步 `arke-app` 版本，在三个 CHANGELOG 最前面添加对应的 `## X.Y.Z (日期)` 记录。核实完整源码树和签名身份后，用空目录构建：

```powershell
.\installer\build-dirweave.ps1 -Release -OutputDir .\target\publish-1.4.4
```

- 正式构建将中间产物写入新目录 `target/dirweave-dist-<版本>`。如该目录已存在，脚本会停止，避免覆盖已核验的程序。普通构建使用 `target/dirweave-dev`。
- 此脚本只在本机准备文件，不上传，不推送，不改远端。检查源码压缩包与待发布提交一致。正式发布时，先将对应代码（包括公钥和构建脚本）推到自己的仓库。选择该提交为标签目标，在 `michaelwoooo/DirWeave` 创建 `v1.4.4` 草稿，仅上传 **15 个已核验的发布文件**（不包含运行时生成的个人数据目录），不要把附件再整体压缩后上传。确认无误再发布，不勾选预发行版。不要使用上游 Arke 的发布任务或其密钥。
- 15 个文件：两个 EXE、两个 EXE 的 `.sha256`、对应的 Source.zip、英文 notes.md、两份中文 changelog，加上两个 EXE、源码包及三份说明各自的 `.minisig`，另加对应的官方 WinMerge 完整源码 `winmerge-2.16.60.2-full-src.7z`（非自动更新载荷）。GitHub 自动生成的源代码链接不能替代尚未推送的本地修改。Minisign 签名绑定文件名和版本；它不是 Windows Authenticode 发布者证书。不要重命名或改动签好的文件。
- 从 1.0.0 更新时，务必保留原更新公钥。每次发布后保留旧版本和签名以备手动恢复。
