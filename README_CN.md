# VIctory-NVIDIA 中文版

本项目是开源项目 [trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)（基于上游提交 `c71899d9`）的**简体中文汉化编译版**，遵循原项目 **GPL-3.0-or-later** 开源协议，不包含任何游戏本体文件。

- 英文原版说明文档：[README.md](README.md)
- 预编译成品下载：[Releases](https://github.com/Pasukalu/VIctory-NVIDIA-CN/releases/latest)

## 中文版主要改动

1. **游戏内覆盖层中文渲染引擎（Windows GDI）**
   - 原版覆盖层仅支持 5×7 ASCII 点阵字体，无法显示中文。
   - 本版本在 `crates/victory-gpu/src/host/font.rs` 中新增基于 Windows GDI（`Microsoft YaHei UI` 灰度抗锯齿 + 字符位图缓存）的 Unicode / 简体中文渲染支持，适配 720p / 1080p / 1440p / 4K 分辨率及全部 D3D12 交换链像素格式（`R8G8B8A8`、`B8G8R8A8`、`R10G10B10A2`、`R16G16B16A16_FLOAT`）。
   - 支持全角/半角列宽对齐与精确鼠标悬停/点击命中判定，存档列表可正常显示中文文件名。
2. **游戏内菜单与面板全中文化**
   - **F1 设置菜单**：全部设置项、选项值、三行功能说明、操作项、二次确认提示、按键绑定子菜单、存档导入/导出子菜单、左上角帧率显示与首次预热提示。
   - **F2 帧率瓶颈提示（Advisor）**：实时瓶颈分析（显卡 / CPU / 显存 / 着色器编译 / 帧率上限）与优化建议。
   - **F3 性能统计面板（Panel）**：帧率、帧时、DLSS/帧生成/光追状态、显存与内存占用及 2 分钟实时曲线图例。
   - **顶部启动通知**：显卡型号、DLSS / FSR 3 / FSR 4 / MFG Unlocker 状态提示与音频输出缺失提醒。
3. **启动器与命令行中文化 + 防乱码**
   - 汉化 `victory.exe` 全部子命令帮助信息、交互式 SDK/运行库下载提示（NVIDIA DLSS、AMD FSR 3、D3D12 Agility SDK、MFG Unlocker）、着色器预加载/清理提示与虚拟内存警告。
   - 启动入口自动切换控制台代码页为 UTF-8（`65001`），避免在简体中文 Windows 默认控制台直接双击运行时出现中文乱码。

## 快速开始

1. 前往 [Releases](https://github.com/Pasukalu/VIctory-NVIDIA-CN/releases/latest) 下载 `victory.exe`。
2. 将 `victory.exe` 放到**你自己的游戏目录**中，与 `game_scarlett_master.exe` 位于同一文件夹。
3. 直接双击 `victory.exe` 启动（若 Windows SmartScreen 提示未知发布者，点击「更多信息」→「仍要运行」）。
4. 首次启动会按需询问是否自动下载 NVIDIA DLSS / AMD FSR 3 / 微软 D3D12 Agility SDK（Windows 10）等官方组件，均从对应官方源获取并校验签名/哈希。

### 游戏内快捷键

| 快捷键 | 功能 |
| --- | --- |
| **F1** | 打开/关闭中文设置菜单（支持方向键+回车、手柄及鼠标悬停/点击/滚轮） |
| **F2** | 开关顶部帧率瓶颈提示 |
| **F3** | 开关左上角详细性能统计面板 |
| **F8** | 实时切换载具视角自动回正 |
| **F9** | 手动切换鼠标指针锁定 |
| **`[` / `]`** | 降低 / 提高鼠标灵敏度（每次 15%） |

## 自行从源码编译

需要安装 [Rust](https://rustup.rs)（工具链版本见 `rust-toolchain.toml`）与 [Visual Studio Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)（勾选「使用 C++ 的桌面开发」）：

```powershell
git clone https://github.com/Pasukalu/VIctory-NVIDIA-CN.git
cd VIctory-NVIDIA-CN
cargo build --release --locked -p victory
```

编译产物位于 `target\release\victory.exe`。

## 开源许可与致谢

- 上游项目：[trustno1-coder/VIctory-NVIDIA](https://github.com/trustno1-coder/VIctory-NVIDIA)
- 开源协议：[GPL-3.0-or-later](LICENSE)
- 本仓库及发行版**不包含任何受版权保护的游戏文件**。
