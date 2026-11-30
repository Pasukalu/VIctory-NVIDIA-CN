//! The F1 settings menu. F1 shows and hides it while our window has the
//! focus; Up/Down pick a setting, Left/Right change it, Enter runs the line
//! picked (save, save and restart, preload shaders, clear the shader cache,
//! reset, close), Esc closes. Preloading saves, ends this run and has the
//! launcher make every shader before the title starts again
//! (`VICTORY_PRELOAD=1`, `victory preload`); clearing does the same but has it
//! delete the shaders and pipelines made so far instead
//! (`VICTORY_CLEAR_SHADERS=1`, `victory clear-shaders`). Both ask for a second
//! Enter first. While it is
//! shown the title sees no keyboard (`crate::SETTINGS_MENU_OPEN`, read by the
//! input module). By default a pad still works. With `VICTORY_MENU_PAD=1`,
//! press both stick buttons on the physical pad in slot 0 to toggle F1. Use the D-pad to
//! navigate, A to select, and B to go back.
//!
//! The settings are read once at start, so a change is saved at once (as well as by the save
//! lines) to the file
//! `VICTORY_MENU_FILE` names (`scripts\play-foxhound.ps1` sets it to
//! `victory-settings.txt` in the repository's folder and applies it at every
//! start) and takes effect at the next start; "SAVE AND RESTART" starts the
//! launcher again (`VICTORY_MENU_PLAY`, with `VICTORY_MENU_ARGS`) and ends
//! this run. The `VICTORY_MENU_...` settings are the launcher's own choices
//! (DLSS mode, frame generation, frame rate, console, picture size), which it
//! turns into the layer's switches; the others are the switches themselves.
//!
//! In every build, as the stats panel is. Drawn as
//! that panel is: white text on a black box, copied onto the swap chain's
//! buffer, in the middle of the picture.

use std::io::{self, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Gdi::ScreenToClient;
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetCursorPos, GetForegroundWindow, GetWindowThreadProcessId};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_DOWN, VK_ESCAPE, VK_F1, VK_LBUTTON, VK_LEFT, VK_RBUTTON, VK_RETURN, VK_RIGHT, VK_UP,
};

use super::font::{cell_px, colours, display_width, draw_text_line, fill_black, pad_to_cols, rim_px, truncate_to_cols};
use super::{Host, HostList, transition};

const COLUMNS: u32 = 60;
/// Lines of the box: a title, a help line, a blank, the settings shown, a
/// blank, what the line picked does (`ABOUT`, else blank), a note and the
/// repository's link.
const ROWS: usize = 20;
const LINES: u32 = ROWS as u32 + 9;
/// The action that preloads shaders, and what is said of it while it is picked.
const PRELOAD: usize = 0;
const ABOUT_PRELOAD: [&str; 3] = [
    "提前编译全部着色器，完成后自动重新启动游戏。",
    "耗时取决于电脑配置 (尤其是 CPU)，可能需要较长时间。",
    "后续更新本程序或显卡驱动后可能需要重新预加载。",
];
/// The action that deletes the shaders and pipelines made so far (`VICTORY_CLEAR_SHADERS=1` at
/// the start it asks for, `victory clear-shaders`), and what is said of it while it is picked.
const CLEAR: usize = 1;
const ABOUT_CLEAR: [&str; 3] = [
    "删除已生成的着色器与管线缓存并重启游戏。",
    "清理后的首次启动可能出现局部画面缺失，重新启动",
    "或执行一次着色器预加载即可恢复。游戏存档会保留。",
];
/// The note after the first Enter on it: the second one does it.
const CONFIRM_CLEAR: &str = "再次按回车确认: 保存、关闭游戏并清理着色器缓存";
/// The line that sets every setting back to the play defaults.
const RESET: usize = 2;
/// The actions that export and import the game's save (`crate::save_share`), and what is said
/// of them while they are picked.
const EXPORT: usize = 3;
const IMPORT: usize = 4;
const ABOUT_EXPORT: [&str; 3] = [
    "将当前存档打包为 ZIP，保存至游戏目录下的 Saves 文件夹。",
    "可直接分享该 ZIP 文件。原存档保持不变，",
    "不会包含游戏自身的系统设置。",
];
const ABOUT_IMPORT: [&str; 3] = [
    "请先将存档 ZIP 放入 game_scarlett_master.exe 旁的",
    "Saves 文件夹，再按回车从列表中选择导入。",
    "导入不会覆盖你的游戏系统设置。",
];
/// The list IMPORT SAVE opens: the saves in `Saves`, then a line back to the settings.
const PICK_TITLE: &str = "导入存档                                  ESC 返回";
const PICK_HELP: &str = "上下键选择  连续按两次回车导入该存档";
const PICK_NONE: &str = "  暂无存档: 请先将存档 ZIP 放入游戏目录的 Saves 文件夹";
const PICK_BACK: &str = "返回设置菜单";
const ABOUT_PICK: [&str; 3] = [
    "此处列出游戏目录 Saves 文件夹中的存档 ZIP (按最新排序)。",
    "连续按两次回车将导入选中存档并自动重启游戏。",
    "导入前会自动将你现有的旧存档打包备份到 Saves。",
];
/// The note after the first Enter on a save in the list: the second one imports it.
const CONFIRM_IMPORT: &str = "再次按回车确认: 导入该存档并重启游戏";
/// The longest save name shown in the list (in half-width columns).
const IMPORT_NAME: usize = 56;

/// A save's file name as the menu can show it.
fn shown_name(name: &str) -> String {
    let cleaned: String = name.chars().map(|c| if c.is_control() { '-' } else { c }).collect();
    truncate_to_cols(&cleaned, IMPORT_NAME)
}

/// The setting that turns MFG Unlocker on, and what is said of it while it is picked.
const MFG: &str = "VICTORY_MFG_UNLOCKER";
/// The setting that forces 3x DLSS frame generation on an RTX 40 card through MFG Unlocker, and
/// what is said of it while it is picked.
const FORCE_MFG: &str = "VICTORY_FORCE_MFG_RTX40";
const ABOUT_FORCE_MFG: [&str; 3] = [
    "RTX 40 系列: 通过 MFG Unlocker (MOD) 开启 3X DLSS 帧生成。",
    "RTX 40 无硬件帧率调节，帧间隔均匀度略逊于 2X。",
    "若显卡不支持则保持 2X。将在下次启动时生效。",
];
const ABOUT_MFG: [&str; 3] = [
    "第三方 MOD: 用于在 RTX 20/30 显卡上解锁 DLSS 帧生成。",
    "开启后将自动从 GitHub 下载，配合 DLSS 帧生成使用。",
    "NVIDIA 官方不支持此 MOD，若遇崩溃请关闭此项。",
];
/// The DLSS setting, and what is said while it is picked on in a start without NVIDIA's files.
const DLSS: &str = "VICTORY_MENU_DLSS";
const ABOUT_NO_DLSS: [&str; 3] = [
    "缺少 NVIDIA DLSS 运行文件 (约 70 MB，来自 NVIDIA)。",
    "在 victory.exe 启动时选择「保存并立即重启」即可自动下载。",
    "使用脚本启动器时，请运行 Get-NVIDIA-DLSS.cmd。",
];
/// Frame generation that this run did not start with.
const ABOUT_FRAMEGEN_RESTART: [&str; 3] = [
    "开启帧生成需要重启游戏: 本次启动未初始化帧生成。",
    "选择「保存并立即重启」即可启用帧生成功能。",
    "重启启用后，即可在游戏内实时调整倍率或关闭。",
];
const FRAMEGEN: &str = "VICTORY_MENU_FRAMEGEN";
/// The console, and the picture row of each: only the one of the console picked is shown.
const CONSOLE: &str = "VICTORY_MENU_CONSOLE";
const X_RES: &str = "VICTORY_MENU_RES";
const S_RES: &str = "VICTORY_MENU_S_RES";
const S_MODES: [(&str, &str); 4] = [("720", "quality"), ("626", "balanced"), ("540", "performance"), ("360", "ultraperformance")];
const ABOUT_S_RES: [&str; 3] = [
    "游戏内部渲染分辨率 (最终输出画面固定为 1920x1080)。",
    "非 720p 档位需开启 DLSS: 720 质量 / 626 平衡 / 540 性能 /",
    "360 超高性能。不支持 DLAA (会导致启动阶段闪退)。",
];
/// The note after the first Enter on it: the second one does it.
const CONFIRM_PRELOAD: &str = "再次按回车确认: 保存、关闭游戏并开始预加载着色器";
/// The last line of the box: where this build comes from.
const REPO: &str = "GITHUB.COM/TRUSTNO1-CODER/VICTORY-NVIDIA (中文版)";
const UPLOADS: usize = 4;

/// A setting: the variable, its name in the menu, the values it takes
/// (`""`: not set, the build's own default), and whether a change applies at once.
struct Item {
    var: &'static str,
    label: &'static str,
    values: &'static [(&'static str, &'static str)],
    live: bool,
}

impl Item {
    /// Its values: [`ADAPTER`]'s are the PC's cards, found at the first look.
    fn values(&self) -> &'static [(&'static str, &'static str)] {
        if self.var == ADAPTER { adapters() } else { self.values }
    }
}

/// The card the game runs on (`VICTORY_ADAPTER`, a part of its name; empty: the one the monitor
/// is plugged into, else the one with the most memory). Read at the start: a change restarts.
const ADAPTER: &str = "VICTORY_ADAPTER";

/// AUTO, then each card of the PC's with 2 GB of its own memory or more (no virtual displays,
/// no integrated GPUs), by its full name.
fn adapters() -> &'static [(&'static str, &'static str)] {
    static ALL: std::sync::OnceLock<&'static [(&'static str, &'static str)]> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut all: Vec<(&'static str, &'static str)> = vec![("", "自动")];
        #[cfg(windows)]
        // SAFETY: a factory of our own, adapters only described.
        unsafe {
            use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1};
            if let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() {
                for i in 0.. {
                    let Ok(adapter) = factory.EnumAdapters1(i) else { break };
                    let Ok(desc) = adapter.GetDesc1() else { continue };
                    if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || (desc.DedicatedVideoMemory as u64) < (2 << 30) {
                        continue;
                    }
                    let len = desc.Description.iter().position(|&c| c == 0).unwrap_or(desc.Description.len());
                    let name = String::from_utf16_lossy(&desc.Description[..len]).trim().to_owned();
                    if all.iter().any(|(v, _)| *v == name) {
                        continue;
                    }
                    let gb = (desc.DedicatedVideoMemory as u64 + (512 << 20)) >> 30;
                    let shown = format!("{} {gb} GB", name.trim_start_matches("NVIDIA ").trim_start_matches("GeForce ").to_ascii_uppercase());
                    all.push((Box::leak(name.into_boxed_str()), Box::leak(shown.into_boxed_str())));
                }
            }
        }
        Box::leak(all.into_boxed_slice())
    })
}

const ON_UNSET: &[(&str, &str)] = &[("1", "开启"), ("", "关闭")];
const UNSET_ON: &[(&str, &str)] = &[("", "关闭"), ("1", "开启")];
const STAGES: &[(&str, &str)] = &[("2", "2 级"), ("1", "1 级"), ("0", "0 (关闭)")];
const ABOUT_SHADOW_LIFT: [&str; 3] = [
    "在界面合成前适度提亮画面暗部像素。",
    "0% 为关闭，100% 为最大暗部灰度提亮。",
    "实时生效并自动保存，无需重启游戏。",
];

/// The first value of each is what the launcher starts with.
#[rustfmt::skip]
const ITEMS: &[Item] = &[
    Item { var: "VICTORY_ADVISOR", label: "帧率瓶颈提示 (F2)", values: &[("0", "关闭"), ("1", "开启")], live: true },
    Item { var: "VICTORY_MENU_DLSS", label: "DLSS 超分模式", values: &[("quality", "质量"), ("balanced", "平衡"), ("performance", "性能"), ("ultraperformance", "超高性能"), ("dlaa", "DLAA (原生)"), ("off", "关闭")], live: false },
    Item { var: "VICTORY_MENU_FRAMEGEN", label: "帧生成倍率", values: &[("0", "关闭"), ("2", "2X"), ("3", "3X"), ("4", "4X"), ("5", "5X"), ("6", "6X (最高)")], live: false },
    Item { var: "VICTORY_MENU_FG_TYPE", label: "帧生成类型", values: &[("auto", "自动"), ("dlss", "DLSS"), ("fsr", "FSR 3 (旧卡)"), ("fsr4", "FSR 4 (实验性)")], live: false },
    Item { var: "VICTORY_MOVIE_GATE", label: "过场动画暂停帧生成", values: UNSET_ON, live: false },
    Item { var: MFG, label: "MFG 解锁器 (RTX 20/30 MOD)", values: UNSET_ON, live: false },
    Item { var: FORCE_MFG, label: "RTX 40 强制 3X (MOD)", values: UNSET_ON, live: false },
    Item { var: "VICTORY_MENU_FPS", label: "帧率上限", values: &[("1000", "无限制"), ("120", "120"), ("60", "60"), ("30", "30 (主机原版)")], live: false },
    Item { var: "VICTORY_FPS_LINE", label: "左上角帧率显示", values: &[("1", "开启"), ("0", "关闭")], live: true },
    Item { var: "VICTORY_PANEL", label: "性能统计面板 (F3)", values: &[("0", "关闭"), ("1", "开启")], live: true },
    Item { var: "VICTORY_FULLSCREEN", label: "无边框全屏", values: UNSET_ON, live: false },
    Item { var: "VICTORY_CONTROLS", label: "控制方式", values: &[("", "自动"), ("keyboard", "键鼠"), ("gamepad", "手柄"), ("dualsense", "DualSense (原生)")], live: false },
    Item { var: "VICTORY_MOUSE_CAPTURE", label: "鼠标指针锁定", values: UNSET_ON, live: false },
    Item { var: "VICTORY_MNK", label: "键鼠控制模式", values: UNSET_ON, live: false },
    Item { var: BINDS, label: "按键绑定设置", values: &[("", "按回车打开")], live: false },
    Item { var: "VICTORY_VEHICLE_AUTO_CENTER", label: "载具视角自动回正", values: UNSET_ON, live: true },
    Item { var: "VICTORY_IME_ENGLISH", label: "强制英文输入法", values: UNSET_ON, live: false },
    Item { var: ADAPTER, label: "显卡选择", values: &[("", "自动")], live: false },
    Item { var: "VICTORY_MENU_CONSOLE", label: "模拟主机型号", values: &[("series-x", "Series X"), ("series-s", "Series S (更快)")], live: false },
    Item { var: X_RES, label: "Series X 画面分辨率", values: &[("1440", "2560x1440"), ("1080to1440", "1080p 升 1440p"), ("4k", "3840x2160")], live: false },
    Item { var: S_RES, label: "Series S 渲染分辨率", values: &[("720", "1280x720 (原版)"), ("626", "1113x626"), ("540", "960x540"), ("360", "640x360 (最快)")], live: false },
    Item { var: "VICTORY_DLSS_PRESET", label: "DLSS 预设模型", values: &[("", "默认"), ("auto", "自动 (按档位)"), ("k", "K"), ("j", "J"), ("m", "M"), ("l", "L")], live: false },
    Item { var: "VICTORY_AMBIENT", label: "环境光估算", values: &[("0.8", "0.8"), ("1", "1"), ("0.5", "0.5"), ("", "关闭")], live: false },
    Item { var: "VICTORY_SHADOW_LIFT", label: "暗部灰度提亮", values: &[("0", "0% (关闭)"), ("0.03", "10%"), ("0.06", "20%"), ("0.09", "30%"), ("0.12", "40%"), ("0.15", "50%"), ("0.18", "60%"), ("0.21", "70%"), ("0.24", "80%"), ("0.27", "90%"), ("0.3", "100% (最大)")], live: true },
    Item { var: "VICTORY_PROBE_NEUTRAL", label: "中性光照探针", values: &[("0.3", "开启"), ("0", "关闭")], live: false },
    Item { var: "VICTORY_AMBIENT_SPECULAR", label: "反射环境估算", values: ON_UNSET, live: false },
    Item { var: "VICTORY_AMBIENT_AIR", label: "雾效亮度上限", values: &[("1", "1"), ("1.5", "1.5"), ("2", "2"), ("", "无限制")], live: false },
    Item { var: "VICTORY_BVH_BUILDER", label: "光线追踪 (软件)", values: UNSET_ON, live: false },
    Item { var: "VICTORY_HW_RT", label: "硬件光线追踪 (DXR)", values: UNSET_ON, live: false },
    Item { var: "VICTORY_WATER_LIGHT", label: "水体深度光照", values: UNSET_ON, live: false },
    Item { var: "VICTORY_LEAVE_OUT", label: "人脸重定位与热浪", values: &[("02384a60fda6f2d0,731a39171b568298", "跳过 (推荐)"), ("", "运行 (较慢/拖影)")], live: false },
    Item { var: "VICTORY_EARLY_DEPTH", label: "提前深度测试", values: ON_UNSET, live: false },
    Item { var: "VICTORY_WC_NO_BACK", label: "跳过大缓冲回拷", values: ON_UNSET, live: false },
    Item { var: "VICTORY_SOFT_VIEWS", label: "软视图 (防切镜卡顿)", values: &[("copies", "开启"), ("", "关闭")], live: false },
    Item { var: "VICTORY_TEXTURE_NO_WAIT", label: "纹理加载不等待", values: ON_UNSET, live: false },
    Item { var: "VICTORY_PAINTED_EVERY", label: "重绘纹理检测频率", values: &[("", "关闭"), ("1", "每帧"), ("4", "每 4 帧")], live: false },
    Item { var: "VICTORY_RELAY", label: "中继提交 (提速/破面)", values: STAGES, live: false },
    Item { var: "VICTORY_CARD_STEPS", label: "GPU 端步骤执行", values: STAGES, live: false },
    Item { var: "VICTORY_PLACED_FILLS", label: "放置拷贝后直接读取", values: UNSET_ON, live: false },
    Item { var: "VICTORY_NARROW_BARRIERS", label: "精细 GPU 屏障", values: UNSET_ON, live: false },
    Item { var: "VICTORY_INDIRECT_BATCH", label: "间接绘制合批", values: STAGES, live: false },
    Item { var: "VICTORY_CARD_BUFFERS_MIN_KB", label: "GPU 比对最小缓冲 (KB)", values: &[("64", "64"), ("1024", "1024")], live: false },
    Item { var: "VICTORY_PORT_CONSTANTS", label: "常量堆常驻显存", values: UNSET_ON, live: false },
    Item { var: "VICTORY_THIN", label: "精简命令列表 (THIN)", values: ON_UNSET, live: false },
    Item { var: "VICTORY_JOIN_PARTS", label: "合并提交分段数", values: &[("8", "8"), ("", "1 (关闭)")], live: false },
    Item { var: "VICTORY_ASYNC_SUBMIT", label: "异步提交 (无 THIN 帧生成)", values: UNSET_ON, live: false },
];

fn about_item(var: &str) -> [&'static str; 3] {
    match var {
        "VICTORY_ADVISOR" => [
            "在屏幕顶部实时分析当前帧率瓶颈 (显卡、CPU、着色器编译)",
            "并给出优化建议。游玩时可按 F2 随时开关。",
            "",
        ],
        DLSS => [
            "NVIDIA DLSS: 以较低内部分辨率渲染再超分输出。",
            "质量档画质最佳，性能档帧率更高。需 RTX 显卡。",
            "关闭则使用游戏原版渲染与超分方式。",
        ],
        FRAMEGEN => [
            "在游戏帧之间生成过渡帧，让画面更流畅但略微增加延迟。",
            "2X 显示双倍帧率；3X 及以上倍率需要 RTX 50 系列显卡",
            "(或在旧卡通过第三方 MOD 解锁)。",
        ],
        "VICTORY_MENU_FG_TYPE" => [
            "选择帧生成方案: RTX 40 及以上使用 DLSS，旧卡可使用",
            "AMD FSR 3 (最高 2X)。自动模式会按当前显卡自动选择。",
            "",
        ],
        "VICTORY_MOVIE_GATE" => [
            "开启后，游戏播放过场视频时暂停帧生成。",
            "由于游戏中几乎每帧都会处理视频，开启可能导致",
            "整个游戏过程中帧生成一直处于暂停状态。",
        ],
        "VICTORY_MENU_FPS" => [
            "限制最高输出帧率。30 为主机原版帧率。",
            "设置上限可让帧时间更平稳并降低显卡发热。",
            "选择「无限制」则不限帧率。",
        ],
        "VICTORY_FPS_LINE" => [
            "在屏幕左上角显示简洁的当前帧率 (FPS) 与帧生成帧率。",
            "",
            "",
        ],
        "VICTORY_PANEL" => [
            "显示详细性能统计面板: 帧时间、显卡与内存占用、",
            "跳过绘制数及 2 分钟实时曲线。游玩时可按 F3 开关。",
            "",
        ],
        "VICTORY_FULLSCREEN" => [
            "开启: 游戏以无边框全屏窗口填满整个屏幕。",
            "关闭: 普通窗口模式，可自由拖动与调整大小。",
            "",
        ],
        "VICTORY_CONTROLS" => [
            "自动: 默认手柄提示，开启键鼠模式后切换为键盘提示。",
            "手柄 / DualSense: 仅使用手柄；键鼠: 始终启用键鼠。",
            "",
        ],
        "VICTORY_MOUSE_CAPTURE" => [
            "开启: 游玩时将鼠标锁定在游戏窗口内并隐藏光标。",
            "关闭: 鼠标指针保持自由移动。",
            "",
        ],
        "VICTORY_MNK" => [
            "开启: 使用键盘和鼠标游玩 (可在按键绑定中修改键位)，",
            "并显示键盘按键提示。关闭: 仅手柄游玩与手柄提示。",
            "",
        ],
        BINDS => [
            "按回车打开键位列表，可自定义键盘按键或鼠标按键，",
            "并调整鼠标灵敏度。需先开启「键鼠控制模式」。",
            "",
        ],
        "VICTORY_VEHICLE_AUTO_CENTER" => [
            "开启: 驾驶载具时视角会自动回正到车尾方向。",
            "关闭: 视角保持在你手动转动的位置 (也可按 F8 实时切换)。",
            "",
        ],
        "VICTORY_IME_ENGLISH" => [
            "开启: 在游戏窗口内强制切换为英文键盘布局，",
            "防止中文输入法拦截 WASD 等游戏按键。",
            "",
        ],
        ADAPTER => [
            "多显卡电脑可在此指定运行游戏的显卡。",
            "自动模式将交由 Windows 与游戏自动选择。",
            "",
        ],
        "VICTORY_MENU_CONSOLE" => [
            "选择模拟的主机档位。Series X 画质细节更高、分辨率更大；",
            "Series S 细节略低、渲染更快，适合显存或性能较低的显卡。",
            "",
        ],
        X_RES => [
            "Series X 模式下的渲染与输出分辨率，越低帧率越高。",
            "1080p 升 1440p 表示内部以 1080p 渲染并拉伸至 1440p。",
            "",
        ],
        S_RES => ABOUT_S_RES,
        "VICTORY_DLSS_PRESET" => [
            "选择 DLSS 超分预设模型。默认使用游戏自带预设；",
            "自动模式按 NVIDIA 针对当前档位的推荐选择，也可手动指定。",
            "",
        ],
        "VICTORY_AMBIENT" => [
            "在未开启光追时估算环境光照。数值越高暗处越亮。",
            "关闭则不做估算，室内和阴影区域会明显偏暗。",
            "",
        ],
        "VICTORY_PROBE_NEUTRAL" => [
            "开启: 在缺少光照估算的位置使用中性灰光，避免偏色。",
            "开启光线追踪或关闭环境光估算时此项无效。",
            "",
        ],
        "VICTORY_AMBIENT_SPECULAR" => [
            "开启: 为反射提供替代环境贴图而非仅反射天空。",
            "有时可能出现异常偏色，如反射颜色异常请关闭此项。",
            "",
        ],
        "VICTORY_AMBIENT_AIR" => [
            "限制雾效与空气薄雾的最大亮度，降低可避免雾气过曝。",
            "无限制则按游戏原始计算结果渲染。",
            "",
        ],
        "VICTORY_BVH_BUILDER" => [
            "开启游戏的光线追踪 (光照、阴影与反射)。",
            "画质最佳，但性能开销较大且需要更多显存。",
            "关闭时将使用环境光估算替代。",
        ],
        "VICTORY_HW_RT" => [
            "使用显卡硬件光追核心 (DXR) 执行游戏光追 (实验性)。",
            "用于替代上方软件光追，无需同时开启；会重新翻译光追着色器。",
            "",
        ],
        "VICTORY_WATER_LIGHT" => [
            "开启: 渲染水体自身深度光照效果。",
            "关闭: 水面颜色偏深偏蓝，可略微提升帧率并避免水下黑块。",
            "",
        ],
        "VICTORY_LEAVE_OUT" => [
            "跳过: 略过人脸重定位与热浪扭曲两个耗时通道，帧率更高，",
            "且可避免部分显卡画面异常。运行: 完整执行这两个通道。",
            "",
        ],
        "VICTORY_EARLY_DEPTH" => [
            "开启: 与主机一致，在着色前剔除被遮挡像素，可提升帧率。",
            "关闭仅用于画面排查测试。",
            "",
        ],
        "VICTORY_WC_NO_BACK" => [
            "开启: 着色器写入大缓冲区的数据保留在显存中，不每帧回拷",
            "到内存，可明显提速。仅排查画面缺失时才需关闭。",
            "",
        ],
        "VICTORY_SOFT_VIEWS" => [
            "开启: 将双重映射内存保留为副本而非 Windows 视图，",
            "可避免镜头切换时出现短暂冻结卡顿。",
            "",
        ],
        "VICTORY_TEXTURE_NO_WAIT" => [
            "开启: 纹理尚未加载完成时先显示已有低清版本而不等待，",
            "可减少卡顿，代价是纹理可能会短暂模糊一下。",
            "",
        ],
        "VICTORY_PAINTED_EVERY" => [
            "定期检查游戏悄悄重绘的纹理。频率越高画面更新越及时，",
            "但会增加性能开销。关闭则只执行常规检查。",
            "",
        ],
        "VICTORY_RELAY" => [
            "由独立线程向显卡提交绘制指令。等级越高速度越快，",
            "部分电脑若出现三角形破面可调低此等级。",
            "",
        ],
        "VICTORY_CARD_STEPS" => [
            "将原本在 CPU 端等待显卡的步骤改为在 GPU 端顺序执行。",
            "等级越高越快，如遇画面异常请调低此等级。",
            "",
        ],
        "VICTORY_PLACED_FILLS" => [
            "开启: 拷贝后紧接着的填充直接从显存读取而无需等待，",
            "部分配置下可提升帧率。",
            "",
        ],
        "VICTORY_NARROW_BARRIERS" => [
            "开启: GPU 同步屏障仅覆盖实际用到的资源而非全部资源，",
            "可尝试提速；测试项，若画面花屏请关闭。",
            "",
        ],
        "VICTORY_INDIRECT_BATCH" => [
            "将显卡自主生成的间接绘制批量提交。等级越高合批越多、",
            "帧率越高；若出现部分物体缺失请调低等级。",
            "",
        ],
        "VICTORY_CARD_BUFFERS_MIN_KB" => [
            "改为在 GPU 端检测改动的最小游戏缓冲区大小。",
            "设为 64 可减轻 CPU 负担，但会多占用一点显存。",
            "",
        ],
        "VICTORY_PORT_CONSTANTS" => [
            "开启: 游戏小型图形常量堆直接常驻显存而不额外拷贝。",
            "测试项，若画面异常请关闭。",
            "",
        ],
        "VICTORY_THIN" => [
            "开启: 在多线程上录制游戏绘制调用，通常帧率更高。",
            "帧生成需要开启此项 (或开启下方的异步提交)。",
            "",
        ],
        "VICTORY_JOIN_PARTS" => [
            "控制合并提交给显卡的命令段数量。",
            "设为 8 可减少提交次数、降低 CPU 开销。",
            "",
        ],
        "VICTORY_ASYNC_SUBMIT" => [
            "开启: 由独立线程按顺序向显卡提交任务，",
            "可在关闭精简命令列表 (THIN) 时依然使用帧生成。",
            "",
        ],
        MFG => ABOUT_MFG,
        FORCE_MFG => ABOUT_FORCE_MFG,
        "VICTORY_SHADOW_LIFT" => ABOUT_SHADOW_LIFT,
        _ => [""; 3],
    }
}

/// What the action lines without a note of their own do.
const ABOUT_SAVE_RESTART: [&str; 3] = [
    "保存当前所有设置并立即重启游戏使其生效。",
    "上次存档之后未保存的游戏进度将会丢失。",
    "",
];
const ABOUT_SAVE_NEXT: [&str; 3] = [
    "保存当前设置以供下次启动使用。",
    "每次修改项其实已自动保存，此项仅用于手动确认写入。",
    "",
];
const ABOUT_RESET: [&str; 3] = [
    "删除已保存的配置文件，下次启动时恢复全部默认设置。",
    "你的游戏存档会被完整保留。",
    "",
];
const ABOUT_CLOSE: [&str; 3] = [
    "关闭设置菜单。你的各项修改均已自动保存。",
    "",
    "",
];
const ABOUT_SAVE_QUIT: [&str; 3] = [
    "保存当前所有设置并直接退出游戏。",
    "上次存档之后未保存的游戏进度将会丢失。",
    "",
];
/// The lines after the settings; the three that save are the last.
const ACTIONS: [&str; 9] = [
    "预加载全部着色器 (将重启游戏)",
    "清理着色器缓存 (将重启游戏)",
    "重置全部设置为默认",
    "导出当前存档 (保存至游戏目录 Saves)",
    "导入存档 (从 Saves 文件夹选择)",
    "关闭菜单",
    "保存设置并退出游戏",
    "保存设置并立即重启",
    "保存设置 (下次启动生效)",
];
/// The line that closes the menu, and the lines that save: and close the game, and start it
/// again, and no more.
const CLOSE: usize = 5;
const SAVE_QUIT: usize = 6;
const SAVE_RESTART: usize = 7;
const SAVE_NEXT: usize = 8;
/// The line under MOUSE AND KEYBOARD that opens the list of key bindings ([`binds`]):
/// a setting of one value, never saved.
const BINDS: &str = "VICTORY_MENU_KEY_BINDINGS";
const BINDS_TITLE: &str = "按键绑定设置                               ESC 返回";
const BINDS_HELP: &str = "上下键选择  按回车后按下新按键或鼠标键  左右调灵敏度";
const BINDS_BACK: &str = "返回设置菜单";
const BINDS_OFF: &str = "请先开启「键鼠控制模式」并重启游戏后再修改键位";
/// A wait for a key ended because another program came in front ([`binds::Heard::Lost`]).
const BINDS_LOST: &str = "未修改: 游戏窗口已失去焦点";
const ABOUT_BINDS: [&str; 3] = [
    "按下任意键盘按键或鼠标按键即可替换当前行绑定。",
    "按 ESC 取消监听；左右方向键可调节鼠标灵敏度。",
    "修改会立即写入 bindings.ini 并实时生效。",
];

/// What the start a restart asks for does before the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Then {
    /// Nothing: the game at once.
    Play,
    /// Makes every shader first (`VICTORY_PRELOAD=1`, for that start alone).
    Preload,
    /// Deletes the shaders and pipelines made so far first (`VICTORY_CLEAR_SHADERS=1`, for that
    /// start alone).
    ClearShaders,
}

impl Then {
    /// The PowerShell that sets the start's variable, before the launcher's command.
    fn switch(self) -> &'static str {
        match self {
            Then::Play => "",
            Then::Preload => "$env:VICTORY_PRELOAD='1'; ",
            Then::ClearShaders => "$env:VICTORY_CLEAR_SHADERS='1'; ",
        }
    }
}

fn get(var: &str) -> String {
    std::env::var(var).unwrap_or_default()
}

/// Where the menu saves: the file `VICTORY_MENU_FILE` names (`victory play` sets it); else,
/// however the game was started (a script, another launcher), the one `victory play` reads at
/// every start, `victory-settings.txt` in `VICTORY_HOME` or `%LOCALAPPDATA%\victory`.
fn settings_file() -> Option<std::path::PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(std::path::PathBuf::from);
    set("VICTORY_MENU_FILE")
        .or_else(|| set("VICTORY_HOME").map(|home| home.join("victory-settings.txt")))
        .or_else(|| set("LOCALAPPDATA").map(|base| base.join("victory").join("victory-settings.txt")))
}

/// The first start of a new victory.exe: the seconds it plays before it starts
/// again by itself (`VICTORY_WARMUP_RESTART`, set by the launcher while the exe
/// has no mark under `%LOCALAPPDATA%\victory\warmed`). On the RTX 5070, every
/// new build's first run stayed at a flat 14 fps (Present ~40 ms) for as long as
/// it ran, and every later run was normal (27-29 fps), even after a first run of
/// 45 seconds; a copy of an exe already run was fast at once (2026-11-27). Likely
/// the driver's cache of the program; not ours to fix, so it is run through once.
/// Draws in a frame from which the warm-up's time counts: the game's scenes
/// (loading into the world: about 300, in the world: thousands), not its
/// title screen and menus (about 10).
const SCENE_DRAWS: u64 = 100;

pub(crate) fn warmup_seconds() -> Option<u64> {
    get("VICTORY_WARMUP_RESTART").parse().ok().filter(|s| *s > 0)
}

/// Marks this victory.exe as warmed up, whether it went down. Only a
/// written mark can end the warm-up: the launcher arms a new one whenever
/// none exists (`apps/victory/src/play.rs`, `warmup_mark`), so the write's
/// result is what decides whether the restart is safe to do.
fn mark_written(mark: &std::path::Path) -> bool {
    if let Some(dir) = mark.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    std::fs::write(mark, "this victory.exe was warmed up (its first start, then a restart)\r\n").is_ok()
}

/// The start's notice lines for the warm-up start ([`warmup_seconds`]).
pub(crate) fn warmup_notice(seconds: u64) -> Vec<String> {
    vec![
        "新版本首次启动: 正在执行一次性预热".to_owned(),
        format!("进入游戏场景 {seconds} 秒后将自动重启一次"),
        "(请在标题界面按 A 进入游戏)".to_owned(),
        "每个新版本仅需预热一次，否则首次运行可能只有约 14 FPS".to_owned(),
        String::new(),
    ]
}

/// Starts `command_line` in a console window of its own, with that console's input and output.
/// (`std::process::Command` always hands its child this process's standard handles: the restarted
/// launcher then wrote into the old launcher's pipe and log, not its own window, and kept the old
/// launcher waiting on that pipe.)
fn new_console(command_line: &str, cwd: Option<&std::ffi::OsStr>) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{CREATE_NEW_CONSOLE, CreateProcessW, PROCESS_INFORMATION, STARTUPINFOW};
    let mut line: Vec<u16> = command_line.encode_utf16().chain(Some(0)).collect();
    let cwd = cwd.map(|p| p.encode_wide().chain(Some(0)).collect::<Vec<_>>());
    // SAFETY: plain structs, zero is their empty value.
    let mut startup: STARTUPINFOW = unsafe { std::mem::zeroed() };
    startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
    let mut process: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: `line` is a writable, terminated UTF-16 string; no handles inherited; this
    // process's environment. The optional directory stays alive through the call.
    let made = unsafe {
        CreateProcessW(
            std::ptr::null(),
            line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            0,
            CREATE_NEW_CONSOLE,
            std::ptr::null(),
            cwd.as_ref().map_or(std::ptr::null(), |p| p.as_ptr()),
            &startup,
            &mut process,
        )
    };
    if made == 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: the two handles CreateProcessW gave, closed once.
    unsafe {
        CloseHandle(process.hThread);
        CloseHandle(process.hProcess);
    }
    Ok(())
}

/// Whether a change of `item` shows at once. Frame generation does when this run started with
/// it ready (the launcher asks for that whenever Streamline is there).
fn live(item: &Item) -> bool {
    item.live || (item.var == "VICTORY_MENU_FRAMEGEN" && crate::streamline::framegen_live())
}

/// Whether the frame-rate line is shown at the top while the menu is closed
/// (`VICTORY_FPS_LINE=0`: not; the menu changes it).
fn fps_line_on() -> &'static AtomicBool {
    static ON: OnceLock<AtomicBool> = OnceLock::new();
    ON.get_or_init(|| AtomicBool::new(std::env::var_os("VICTORY_FPS_LINE").is_none_or(|v| v != "0")))
}

/// That line: the frames rendered a second and, while frame generation shows more, those shown.
fn fps_line() -> Option<String> {
    if !fps_line_on().load(Ordering::Relaxed) {
        return None;
    }
    // The stats panel has that corner (F3), and says the same.
    if super::panel::shown().load(Ordering::Relaxed) {
        return None;
    }
    let fps = f64::from(super::METER_FPS_TENTHS.load(Ordering::Relaxed)) / 10.0;
    if fps <= 0.0 {
        return None;
    }
    Some(match crate::streamline::shown_per_frame() {
        1 => format!("帧率: {fps:.1}"),
        per => format!("帧率: {fps:.1}  帧生成: {:.1}", fps * f64::from(per)),
    })
}

/// The index of `value` among the item's values (an unknown value: shown as
/// itself, at the end).
fn index_of(item: &Item, value: &str) -> Option<usize> {
    if item.var == "VICTORY_SHADOW_LIFT" && value.is_empty() {
        return Some(0);
    }
    item.values().iter().position(|(v, _)| *v == value)
}

/// What the menu shows for `value`: its label, an unknown value as itself,
/// and a value the launcher did not set (a start without play.ps1) as
/// "未设置" rather than a blank.
fn shown_value(item: &Item, value: &str) -> String {
    match index_of(item, value) {
        Some(i) => item.values()[i].1.to_owned(),
        None if value.is_empty() => "未设置".to_owned(),
        None => value.to_ascii_uppercase(),
    }
}

#[derive(Clone, Copy)]
enum MenuKey {
    Keyboard(u16),
    Pad(u16),
}

static MENU_KEYS: Mutex<Vec<MenuKey>> = Mutex::new(Vec::new());

// A toggle stays pending until the frame has applied it or focus loss cancels it.
// The input sampler can run many times before a single presented frame.
static PAD_TOGGLES: AtomicUsize = AtomicUsize::new(0);
// Invalidate pad events even if a frame has already taken them out of the queue.
static PAD_GENERATION: AtomicUsize = AtomicUsize::new(0);

/// Whether F1 is open, and whether a controller toggle is queued or being processed.
pub fn settings_pad_capture() -> (bool, bool) {
    let pending = PAD_TOGGLES.load(Ordering::Acquire) != 0;
    (crate::SETTINGS_MENU_OPEN.load(Ordering::Relaxed), pending)
}

/// Queue a controller action from GameInput's pad sampler. When the pad loses
/// focus or disconnects, cancel its unconsumed actions. Keyboard events retain
/// their original order in both cases.
pub fn settings_pad_key(key: Option<u16>) {
    let mut keys = MENU_KEYS.lock().unwrap_or_else(|e| e.into_inner());
    match key {
        Some(vk) => {
            if vk == VK_F1 {
                PAD_TOGGLES.fetch_add(1, Ordering::Relaxed);
            }
            keys.push(MenuKey::Pad(vk));
        }
        None => {
            PAD_GENERATION.fetch_add(1, Ordering::Release);
            keys.retain(|key| {
                if matches!(key, MenuKey::Pad(VK_F1)) {
                    PAD_TOGGLES.fetch_sub(1, Ordering::Release);
                }
                matches!(key, MenuKey::Keyboard(_))
            });
        }
    }
}

fn focused() -> bool {
    let mut process = 0;
    // SAFETY: plain queries; room for the answer.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.0.is_null() {
            return false;
        }
        GetWindowThreadProcessId(hwnd, Some(&mut process));
    }
    process == std::process::id()
}

/// Keys and mouse buttons pressed, gathered on a thread of their own every 10 ms: a frame
/// lasts 50 ms and more, and a short press or click would fall between two frames.
fn watch_keys() {
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        let _ = std::thread::Builder::new().name("settings menu keys".into()).spawn(|| {
            const WATCHED: [u16; 9] = [VK_F1, VK_UP, VK_DOWN, VK_LEFT, VK_RIGHT, VK_RETURN, VK_ESCAPE, VK_LBUTTON, VK_RBUTTON];
            let ours = focused();
            let mut was = [false; WATCHED.len()];
            for (i, &vk) in WATCHED.iter().enumerate() {
                // SAFETY: a plain query.
                was[i] = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
            }
            loop {
                std::thread::sleep(Duration::from_millis(10));
                let ours = focused();
                let open = Menu::open();
                for (i, &vk) in WATCHED.iter().enumerate() {
                    // SAFETY: a plain query.
                    let down = ours && unsafe { GetAsyncKeyState(i32::from(vk)) } < 0;
                    let is_mouse = vk == VK_LBUTTON || vk == VK_RBUTTON;
                    if down && !was[i] && (!is_mouse || open) {
                        MENU_KEYS.lock().unwrap_or_else(|e| e.into_inner()).push(MenuKey::Keyboard(vk));
                    }
                    was[i] = down;
                }
            }
        });
    });
}

/// The box's size in pixels.
const fn size(scale: u32) -> (u32, u32) {
    let (cw, ch) = cell_px(scale);
    let rim = rim_px(scale);
    (COLUMNS * cw + 2 * rim, LINES * ch + 2 * rim)
}

/// Maps client-area coordinates `(cx, cy)` inside `(client_w, client_h)` to swap-chain
/// coordinates `(bx, by)` inside `(width, height)`.
fn client_to_backbuffer(cx: i32, cy: i32, client_w: i32, client_h: i32, width: u32, height: u32) -> Option<(u32, u32)> {
    if client_w <= 0 || client_h <= 0 || width == 0 || height == 0 {
        return None;
    }
    if cx < 0 || cy < 0 || cx >= client_w || cy >= client_h {
        return None;
    }
    let bx = ((cx as u64 * u64::from(width)) / client_w as u64) as u32;
    let by = ((cy as u64 * u64::from(height)) / client_h as u64) as u32;
    Some((bx.min(width - 1), by.min(height - 1)))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct BoxHit {
    row: usize,
    col: u32,
}

/// Maps swap-chain coordinates `(bx, by)` to the visible row (from `visible_rows`, starting at
/// text line `start_line`) and character column `0..COLUMNS` inside the centered menu box.
fn hit_test_menu_box(
    (bx, by): (u32, u32),
    (width, height): (u32, u32),
    start_line: usize,
    visible_rows: &[usize],
) -> Option<BoxHit> {
    if width == 0 || height == 0 {
        return None;
    }
    let scale = (height / 540).max(1);
    let (cw, ch) = cell_px(scale);
    let rim = rim_px(scale);
    let (full_w, full_h) = size(scale);
    let (w, h) = (full_w.min(width), full_h.min(height));
    let (box_x, box_y) = ((width - w) / 2, (height - h) / 2);
    if bx < box_x || bx >= box_x + w || by < box_y || by >= box_y + h {
        return None;
    }
    let (Some(ix), Some(iy)) = ((bx - box_x).checked_sub(rim), (by - box_y).checked_sub(rim)) else {
        return None;
    };
    let col = ix / cw;
    let line = (iy / ch) as usize;
    if col >= COLUMNS || line >= LINES as usize {
        return None;
    }
    let rel = line.checked_sub(start_line)?;
    let &row = visible_rows.get(rel)?;
    Some(BoxHit { row, col })
}

/// Direction (`-1` or `+1`) for a click at character column `col` on setting row `row`.
fn setting_step(row: usize, col: u32) -> isize {
    let lt_col = 2 + display_width(ITEMS[row].label).max(27) as u32 + 1;
    if col <= lt_col + 1 { -1 } else { 1 }
}

fn painted(lines: &[String], scale: u32, format: DXGI_FORMAT, pitch: usize) -> Vec<u8> {
    let (width, height) = size(scale);
    let (_, ch) = cell_px(scale);
    let rim = rim_px(scale);
    let mut out = fill_black(format, pitch, width, height);
    for (row, line) in lines.iter().take(LINES as usize).enumerate() {
        draw_text_line(&mut out, pitch, format, rim, rim + row as u32 * ch, COLUMNS, scale, line, true);
    }
    out
}

struct Buffers {
    format: DXGI_FORMAT,
    scale: u32,
    pitch: u32,
    uploads: Vec<(ID3D12Resource, *mut u8)>,
    card: ID3D12Resource,
    turn: usize,
    fresh: bool,
    /// The card's buffer was copied into before (it is in the copy-source state;
    /// at first it is in the common state, promoted by the first copy).
    used: bool,
}

// SAFETY: free-threaded resources, and memory only written under the presenter's lock.
unsafe impl Send for Buffers {}

impl Buffers {
    fn new(host: &Host, format: DXGI_FORMAT, scale: u32) -> Option<Buffers> {
        let (width, height) = size(scale);
        let pitch = (width * colours(format)?[0].len() as u32).next_multiple_of(256);
        let bytes = u64::from(pitch) * u64::from(height);
        let uploads = (0..UPLOADS).map(|_| host.upload_buffer(bytes)).collect::<Option<Vec<_>>>()?;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
            Width: bytes,
            Height: 1,
            DepthOrArraySize: 1,
            MipLevels: 1,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
            ..Default::default()
        };
        let mut card: Option<ID3D12Resource> = None;
        // SAFETY: plain creation of a buffer.
        unsafe {
            host.device
                .CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut card)
                .ok()?;
        }
        Some(Buffers { format, scale, pitch, uploads, card: card?, turn: 0, fresh: false, used: false })
    }

    fn write(&mut self, lines: &[String]) {
        if colours(self.format).is_none() {
            return;
        }
        let picture = painted(lines, self.scale, self.format, self.pitch as usize);
        self.turn = (self.turn + 1) % UPLOADS;
        // SAFETY: a mapped upload buffer of the picture's size, which the card read frames ago.
        unsafe { std::ptr::copy_nonoverlapping(picture.as_ptr(), self.uploads[self.turn].1, picture.len()) };
        self.fresh = true;
    }
}

/// The menu of a presenter.
pub(super) struct Menu {
    /// The values chosen, by item (as at start until changed).
    values: Vec<String>,
    /// The values at start, then at the last save: [`Menu::save`] writes what differs.
    started: Vec<String>,
    /// The values at start, never changed: one the list lacks stays in [`Menu::change`]'s cycle.
    launched: Vec<String>,
    /// The line picked: an item, or an action after them.
    at: usize,
    note: String,
    changed: bool,
    /// What the buffer holds: the frame-rate line, or (none) the menu's lines.
    painted: Option<String>,
    buffers: Option<Buffers>,
    failed: bool,
    /// The picture the failed buffers were for: a change of it tries again.
    failed_at: Option<(DXGI_FORMAT, u32)>,
    /// The saves in `Saves` that can be imported (read when the menu opens), and the line
    /// picked in their list (`imports.len()`: the line back), shown while `picking`.
    imports: Vec<String>,
    import_at: usize,
    picking: bool,
    /// The key bindings list, while it is shown.
    binds: Option<binds::Binds>,
    /// Swap-chain dimensions and integer UI scale captured by `draw`.
    backbuffer: (u32, u32),
    scale: u32,
    /// Last mapped swap-chain cursor position, so stationary cursor doesn't fight Up/Down.
    last_cursor: Option<(u32, u32)>,
}

impl Menu {
    pub(super) fn new() -> Menu {
        // Start the key thread now: F1 must be seen while the menu is closed.
        watch_keys();
        // `VICTORY_MENU_OPEN=1`: shown from the start (to look at it in a run nobody presses keys in).
        if std::env::var_os("VICTORY_MENU_OPEN").is_some_and(|v| v == "1") {
            crate::SETTINGS_MENU_OPEN.store(true, Ordering::Relaxed);
        }
        let values: Vec<String> = ITEMS
            .iter()
            .map(|i| {
                let v = get(i.var);
                if i.var == "VICTORY_VEHICLE_AUTO_CENTER" && v != "1" {
                    String::new()
                } else {
                    v
                }
            })
            .collect();
        Menu { started: values.clone(), launched: values.clone(), values, at: 0, note: String::new(), changed: true, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None }
    }

    fn open() -> bool {
        crate::SETTINGS_MENU_OPEN.load(Ordering::Relaxed)
    }

    /// The value of the setting `var` as the menu holds it now.
    fn value(&self, var: &str) -> &str {
        ITEMS.iter().position(|i| i.var == var).map_or("", |i| self.values[i].as_str())
    }

    /// Row `row` is left out: the picture row of the console not picked.
    fn hidden(&self, row: usize) -> bool {
        let series_s = self.value(CONSOLE) == "series-s";
        ITEMS.get(row).is_some_and(|i| if series_s { i.var == X_RES } else { i.var == S_RES })
    }

    /// The rows shown, settings then actions.
    fn rows(&self) -> Vec<usize> {
        (0..ITEMS.len() + ACTIONS.len()).filter(|r| !self.hidden(*r)).collect()
    }

    /// Visible main-menu rows in the current scroll window.
    fn main_visible_rows(&self) -> Vec<usize> {
        let rows = self.rows();
        let total = rows.len();
        let at = rows.iter().position(|r| *r == self.at).unwrap_or(0);
        let first = at.saturating_sub(ROWS / 2).min(total.saturating_sub(ROWS));
        rows[first..(first + ROWS).min(total)].to_vec()
    }

    /// Starting text line and visible save-list rows (`picking` mode).
    fn pick_visible_layout(&self) -> (usize, Vec<usize>) {
        let start_line = if self.imports.is_empty() { 4 } else { 3 };
        let rows = ROWS - (start_line - 3);
        let total = self.imports.len() + 1;
        let first = self.import_at.saturating_sub(rows / 2).min(total.saturating_sub(rows));
        (start_line, (first..(first + rows).min(total)).collect())
    }

    /// Visible key-binding rows in the current scroll window.
    fn bind_visible_rows(b: &binds::Binds) -> Vec<usize> {
        let total = binds::ROWS.len() + 1;
        let first = b.at.saturating_sub(ROWS / 2).min(total.saturating_sub(ROWS));
        (first..(first + ROWS).min(total)).collect()
    }

    /// Starting text line and visible row indices for whichever mode is active.
    fn visible_layout(&self) -> (usize, Vec<usize>) {
        if self.picking {
            self.pick_visible_layout()
        } else if let Some(b) = &self.binds {
            (3, Self::bind_visible_rows(b))
        } else {
            (3, self.main_visible_rows())
        }
    }

    /// The row shown `step` (+1 / -1) from the one picked, round the ends.
    fn step(&self, step: isize) -> usize {
        let rows = self.rows();
        let n = rows.len() as isize;
        match rows.iter().position(|r| *r == self.at) {
            Some(p) => rows[(p as isize + step).rem_euclid(n) as usize],
            None => rows.iter().copied().find(|r| *r > self.at).unwrap_or(rows[0]),
        }
    }

    fn lines(&self) -> Vec<String> {
        self.lines_with_streamline(std::env::var_os("VICTORY_STREAMLINE_DIR").is_some())
    }

    fn lines_with_streamline(&self, streamline_configured: bool) -> Vec<String> {
        if self.picking {
            return self.pick_lines();
        }
        if let Some(b) = &self.binds {
            return self.bind_lines(b);
        }
        let visible = self.main_visible_rows();
        let pad_help = "十字键/方向键选择与修改  A/叉键或回车确认  鼠标点击亦可";
        let (title, help) = match crate::settings_pad_mode() {
            crate::SettingsPadMode::StickShortcut => ("设置菜单          F1 / ESC / L3+R3 / B键 关闭", pad_help),
            crate::SettingsPadMode::MenuOnly => ("设置菜单                F1 / ESC / B键 关闭", pad_help),
            crate::SettingsPadMode::Off => ("设置菜单                            F1 或 ESC 关闭", "上下键选择  左右键修改  回车执行  亦支持鼠标悬停与点击"),
        };
        let mut out = vec![title.to_owned(), help.to_owned(), String::new()];
        for row in visible {
            let cursor = if row == self.at { '>' } else { ' ' };
            let line = if let Some(item) = ITEMS.get(row) {
                let value = &self.values[row];
                let shown = shown_value(item, value);
                let mark = if *value != self.started[row] {
                    if live(item) { " *实时" } else { " *" }
                } else if live(item) {
                    " 实时"
                } else {
                    ""
                };
                format!("{cursor} {} < {shown} >{mark}", pad_to_cols(item.label, 27))
            } else {
                format!("{cursor} {}", ACTIONS[row - ITEMS.len()])
            };
            out.push(truncate_to_cols(&line, COLUMNS as usize));
        }
        while out.len() < 3 + ROWS {
            out.push(String::new());
        }
        out.push(String::new());
        let about = if self.at == ITEMS.len() + PRELOAD {
            ABOUT_PRELOAD
        } else if self.at == ITEMS.len() + CLEAR {
            ABOUT_CLEAR
        } else if self.at == ITEMS.len() + EXPORT {
            ABOUT_EXPORT
        } else if self.at == ITEMS.len() + IMPORT {
            ABOUT_IMPORT
        } else if ITEMS.get(self.at).is_some_and(|i| i.var == MFG) {
            ABOUT_MFG
        } else if ITEMS.get(self.at).is_some_and(|i| i.var == S_RES) {
            ABOUT_S_RES
        } else if ITEMS.get(self.at).is_some_and(|i| i.var == FORCE_MFG) {
            ABOUT_FORCE_MFG
        } else if ITEMS.get(self.at).is_some_and(|i| i.var == "VICTORY_SHADOW_LIFT") {
            ABOUT_SHADOW_LIFT
        } else if ITEMS.get(self.at).is_some_and(|i| i.var == DLSS)
            && !matches!(self.values[self.at].as_str(), "" | "off")
            && !streamline_configured
        {
            ABOUT_NO_DLSS
        } else if ITEMS.get(self.at).is_some_and(|i| i.var == FRAMEGEN && !live(i))
            && !matches!(self.values[self.at].as_str(), "" | "0")
        {
            ABOUT_FRAMEGEN_RESTART
        } else if self.at == ITEMS.len() + SAVE_RESTART {
            ABOUT_SAVE_RESTART
        } else if self.at == ITEMS.len() + SAVE_NEXT {
            ABOUT_SAVE_NEXT
        } else if self.at == ITEMS.len() + SAVE_QUIT {
            ABOUT_SAVE_QUIT
        } else if self.at == ITEMS.len() + RESET {
            ABOUT_RESET
        } else if self.at == ITEMS.len() + CLOSE {
            ABOUT_CLOSE
        } else {
            ITEMS.get(self.at).map_or([""; 3], |i| about_item(i.var))
        };
        out.extend(about.iter().map(|l| (*l).to_owned()));
        out.push(if self.note.is_empty() { "* = 已修改 (标有「实时」项立即生效，其余重启生效)".to_owned() } else { self.note.clone() });
        out.push(REPO.to_owned());
        out
    }

    /// The list KEY BINDINGS opens, in the box's lines.
    fn bind_lines(&self, b: &binds::Binds) -> Vec<String> {
        let mut out = vec![BINDS_TITLE.to_owned(), BINDS_HELP.to_owned(), String::new()];
        let total = binds::ROWS.len() + 1;
        let first = b.at.saturating_sub(ROWS / 2).min(total.saturating_sub(ROWS));
        for row in first..(first + ROWS).min(total) {
            let cursor = if row == b.at { '>' } else { ' ' };
            let line = match binds::ROWS.get(row) {
                Some((name, label)) => {
                    let value = b.value(name);
                    format!("{cursor} {} {}", pad_to_cols(label, 27), if value.is_empty() { "未绑定" } else { &value })
                }
                None => format!("{cursor} {BINDS_BACK}"),
            };
            out.push(truncate_to_cols(&line, COLUMNS as usize));
        }
        while out.len() < 3 + ROWS {
            out.push(String::new());
        }
        out.push(String::new());
        out.extend(ABOUT_BINDS.iter().map(|l| (*l).to_owned()));
        out.push(if self.note.is_empty() { "* = 已修改 (标有「实时」项立即生效，其余重启生效)".to_owned() } else { self.note.clone() });
        out.push(REPO.to_owned());
        out
    }

    /// While a binding waits for its key: the key or button pressed is written.
    fn hear_binding(&mut self) {
        let Some(b) = self.binds.as_mut() else { return };
        let vk = match b.heard() {
            binds::Heard::Key(vk) => vk,
            binds::Heard::Lost => {
                self.note = BINDS_LOST.to_owned();
                self.changed = true;
                return;
            }
            binds::Heard::Nothing => return,
        };
        let (name, label) = binds::ROWS[b.at];
        let key = binds::name(vk);
        self.note = if b.set(name, &key) { format!("{label}: {}", key.to_ascii_uppercase()) } else { "无法保存 bindings.ini".to_owned() };
        self.note = truncate_to_cols(&self.note, COLUMNS as usize);
        self.changed = true;
    }

    /// The list IMPORT SAVE opens, in the box's lines.
    fn pick_lines(&self) -> Vec<String> {
        let (title, help) = if crate::settings_pad_mode() != crate::SettingsPadMode::Off {
            ("导入存档                            ESC 或 B键 返回", "上下键选择  连续按两次回车或 A/叉键 导入")
        } else {
            (PICK_TITLE, PICK_HELP)
        };
        let mut out = vec![title.to_owned(), help.to_owned(), String::new()];
        if self.imports.is_empty() {
            out.push(PICK_NONE.to_owned());
        }
        let (_, visible) = self.pick_visible_layout();
        for row in visible {
            let cursor = if row == self.import_at { '>' } else { ' ' };
            let name = self.imports.get(row).map_or_else(|| PICK_BACK.to_owned(), |n| shown_name(n));
            out.push(truncate_to_cols(&format!("{cursor} {name}"), COLUMNS as usize));
        }
        while out.len() < 3 + ROWS {
            out.push(String::new());
        }
        out.push(String::new());
        out.extend(ABOUT_PICK.iter().map(|l| (*l).to_owned()));
        out.push(if self.note.is_empty() { format!("Saves 中共有 {} 个存档", self.imports.len()) } else { self.note.clone() });
        out.push(REPO.to_owned());
        out
    }

    /// Changes item `i` by `step` (+1 / -1) through its values, and the one it started with if
    /// the list lacks it (set by hand, as `VICTORY_AMBIENT=1.5`): after the last one.
    fn change(&mut self, i: usize, step: isize) {
        let item = &ITEMS[i];
        let listed = item.values();
        let own = self.launched.get(i).filter(|v| index_of(item, v).is_none());
        let n = (listed.len() + usize::from(own.is_some())) as isize;
        let now = index_of(item, &self.values[i])
            .or_else(|| (own == Some(&self.values[i])).then_some(listed.len()))
            .map_or(-1, |x| x as isize);
        let mut next = if now < 0 { if step > 0 { 0 } else { n - 1 } } else { (now + step).rem_euclid(n) };
        // No DLAA on Series S (`S_MODES`): the DLSS line goes past it.
        if item.var == DLSS && listed.get(next as usize).is_some_and(|(v, _)| *v == "dlaa") && self.value(CONSOLE) == "series-s" {
            next = (next + step.signum()).rem_euclid(n);
        }
        // Past the list: `own`, the only value there.
        self.values[i] = listed.get(next as usize).map_or_else(|| own.cloned().unwrap_or_default(), |(v, _)| (*v).to_owned());
        if live(item) {
            self.apply_live(i);
        }
        self.note.clear();
        if item.var == FRAMEGEN && !live(item) && !matches!(self.values[i].as_str(), "" | "0") {
            "开启帧生成需要重启游戏后生效".clone_into(&mut self.note);
        }
        self.match_series_s(item.var);
    }

    /// On Series S the scene's size and DLSS's mode are one choice: a change of either
    /// (`changed`) sets the other. DLSS off is the game's 720, and 720 picked leaves it off.
    fn match_series_s(&mut self, changed: &str) {
        let (Some(dlss), Some(res)) = (ITEMS.iter().position(|i| i.var == DLSS), ITEMS.iter().position(|i| i.var == S_RES)) else {
            return;
        };
        if self.value(CONSOLE) != "series-s" {
            return;
        }
        // DLAA, picked on Series X before the console changed: the game's 720 at quality.
        if self.values[dlss] == "dlaa" {
            "quality".clone_into(&mut self.values[dlss]);
            "720".clone_into(&mut self.values[res]);
            return;
        }
        let off = matches!(self.values[dlss].as_str(), "" | "off");
        if changed == DLSS {
            let size = S_MODES.iter().find(|(_, m)| *m == self.values[dlss]).map_or("720", |(s, _)| *s);
            size.clone_into(&mut self.values[res]);
        } else if changed == S_RES
            && !(off && self.values[res] == "720")
            && let Some((_, mode)) = S_MODES.iter().find(|(s, _)| *s == self.values[res])
        {
            (*mode).clone_into(&mut self.values[dlss]);
        }
    }

    /// A setting the build reads at each use: changed in this run's environment at once.
    fn apply_live(&self, i: usize) {
        let (var, value) = (ITEMS[i].var, &self.values[i]);
        // SAFETY: the variables changed here are read by this build with
        // std::env::var at each use; Windows' environment block is locked by
        // the process heap's routines, and std holds its own lock.
        unsafe {
            if value.is_empty() {
                std::env::remove_var(var);
            } else {
                std::env::set_var(var, value);
            }
        }
        match var {
            // Off (0) or the frames shown for each one rendered, from the next present on.
            "VICTORY_MENU_FRAMEGEN" => crate::streamline::set_framegen(value.parse().unwrap_or(0)),
            "VICTORY_FPS_LINE" => fps_line_on().store(value != "0", Ordering::Relaxed),
            "VICTORY_PANEL" => super::panel::shown().store(value == "1", Ordering::Relaxed),
            "VICTORY_ADVISOR" => super::panel::advisor_shown().store(value == "1", Ordering::Relaxed),
            _ => {}
        }
    }

    /// Writes the changed values over those in the settings file.
    fn save(&mut self) -> bool {
        let Some(path) = settings_file() else {
            self.note = "找不到设置文件保存目录".to_owned();
            return false;
        };
        self.save_to(&path)
    }

    fn write_settings(&self, path: &Path) -> io::Result<()> {
        // Preserve an existing symlink to the settings file when replacing its contents.
        let target;
        let path = if std::fs::symlink_metadata(path).is_ok_and(|entry| entry.is_symlink()) {
            target = std::fs::canonicalize(path)?;
            target.as_path()
        } else {
            path
        };
        let previous = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let mut kept: Vec<(String, String)> = previous
            .lines()
            .filter_map(|l| l.split_once('=').map(|(k, v)| (k.trim().to_owned(), v.trim().to_owned())))
            .filter(|(k, _)| k.starts_with("VICTORY_"))
            .collect();
        for (i, item) in ITEMS.iter().enumerate() {
            if self.values[i] == self.started[i] {
                continue;
            }
            kept.retain(|(k, _)| k != item.var);
            // A launcher's choice back to NOT SET: no line. An empty one would override the
            // launcher's own option (`VICTORY_MENU_CONSOLE=` reads as Series X).
            let value = &self.values[i];
            if value.is_empty() && item.var.starts_with("VICTORY_MENU_") && index_of(item, value).is_none() {
                continue;
            }
            kept.push((item.var.to_owned(), value.clone()));
        }
        let mut text = String::from("# Saved by the F1 menu; applied over the play settings at every start (an empty value: unset).\r\n");
        for (k, v) in &kept {
            text.push_str(&format!("{k}={v}\r\n"));
        }
        let dir = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        std::fs::create_dir_all(dir)?;
        // Publish only after the complete settings file has been written.
        let mut pending = tempfile::NamedTempFile::new_in(dir)?;
        pending.write_all(text.as_bytes())?;
        pending.as_file().sync_all()?;
        pending.persist(path).map(|_| ()).map_err(|error| error.error)
    }

    fn save_to(&mut self, path: &Path) -> bool {
        match self.write_settings(path) {
            Ok(()) => {
                tracing::info!(path = %path.display(), "settings menu: saved");
                self.started = self.values.clone();
                self.note = if std::env::var_os("VICTORY_MENU_FILE").is_some() {
                    "已保存，将在下次启动时生效"
                } else {
                    "已保存，使用 victory.exe 启动游戏时生效"
                }
                .to_owned();
                true
            }
            Err(e) => {
                tracing::warn!(path = %path.display(), error = %e, "settings menu: not saved");
                self.note = "无法保存设置文件".to_owned();
                false
            }
        }
    }

    /// Starts the launcher again in a new console, a few seconds on, and ends this run.
    /// `then` says what that start does before the game ([`Then::switch`]).
    fn restart(&mut self, then: Then) {
        self.restart_as(then, false);
    }

    /// [`Menu::restart`]; `own_command`: without the launcher's line (a start of victory.exe by
    /// hand), with the command this process was started with (a save import, which must not
    /// leave the game running; the settings' restarts keep asking for the launcher).
    fn restart_as(&mut self, then: Then, own_command: bool) {
        let quoted = |s: &std::ffi::OsStr| format!("'{}'", s.to_string_lossy().replace('\'', "''"));
        let (play, args) = match std::env::var_os("VICTORY_MENU_PLAY") {
            // By its variable, not its text: PowerShell also reads typographic quotes as quotes,
            // and a launcher's path with one broke the quoted command (#563).
            Some(_) => ("$env:VICTORY_MENU_PLAY".to_owned(), get("VICTORY_MENU_ARGS")),
            None => {
                let Some(exe) = std::env::current_exe().ok().filter(|_| own_command) else {
                    self.note = "已保存，请手动重新启动启动器".to_owned();
                    return;
                };
                let args: Vec<String> = std::env::args_os().skip(1).map(|a| quoted(&a)).collect();
                (quoted(exe.as_os_str()), args.join(" "))
            }
        };
        let cwd = std::env::var_os("VICTORY_MENU_CWD").filter(|p| !p.is_empty());
        let command = format!(
            "Start-Sleep 3; {}& {play} {args}; if ($LASTEXITCODE) {{ Read-Host '启动失败 (请查看上方输出)。按回车键关闭窗口' }}",
            then.switch()
        );
        let shell = format!(
            "powershell.exe -NoProfile -ExecutionPolicy Bypass -Command \"{}\"",
            command.replace('"', "\\\"")
        );
        match new_console(&shell, cwd.as_deref()) {
            Ok(()) => {
                tracing::info!(command, ?then, "settings menu: restarting");
                // SAFETY: this process, with nothing of its own left to save.
                unsafe {
                    use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
                    TerminateProcess(GetCurrentProcess(), 0);
                }
                std::process::exit(0);
            }
            Err(e) => {
                tracing::warn!(error = %e, "settings menu: restart failed");
                self.note = "已保存，但自动重启失败".to_owned();
            }
        }
    }

    /// The warm-up start ([`warmup_seconds`]): once the game has drawn whole
    /// scenes for that long, this exe is marked as warmed up
    /// (`VICTORY_WARMUP_MARK`) and the game starts again. The time counts
    /// from the first frame of [`SCENE_DRAWS`] draws or more, not from the
    /// start: a player who waited on the title screen ("press A", about ten
    /// draws a frame) was restarted after 20 seconds and still had the 14 fps
    /// first run after it (2026-11-27).
    fn warmup(&mut self) {
        static BEGAN: OnceLock<std::time::Instant> = OnceLock::new();
        static DONE: AtomicBool = AtomicBool::new(false);
        static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let Some(seconds) = warmup_seconds() else { return };
        if DONE.load(Ordering::Relaxed) {
            return;
        }
        let ever = crate::list::draws_ever();
        let this_frame = ever.saturating_sub(LAST.swap(ever, Ordering::Relaxed));
        if BEGAN.get().is_none() && this_frame < SCENE_DRAWS {
            return;
        }
        if BEGAN.get_or_init(std::time::Instant::now).elapsed() < Duration::from_secs(seconds) {
            return;
        }
        DONE.store(true, Ordering::Relaxed);
        let mark = std::path::PathBuf::from(get("VICTORY_WARMUP_MARK"));
        let marked = mark.as_os_str().is_empty() || mark_written(&mark);
        if marked {
            tracing::info!(seconds, mark = %mark.display(), "first start of this victory.exe: warmed up; the game starts again");
            self.restart(Then::Play);
        } else {
            // The launcher arms a warm-up whenever no mark exists: one the
            // host could not write would have the game come back here for
            // ever, so this start goes on at its slow pace instead.
            tracing::warn!(mark = %mark.display(), "first start: the warmed mark could not be written; the game goes on, no restart");
            self.note = "预热完成，但无法写入标记文件，本次将继续运行".to_owned();
        }
    }

    /// Reads which saves `Saves` holds, keeping the one picked if it is still there.
    fn read_imports(&mut self) {
        let picked = self.imports.get(self.import_at).cloned();
        self.imports = crate::save_share::share().map(|s| crate::save_share::exports(&s)).unwrap_or_default();
        self.import_at = picked.and_then(|p| self.imports.iter().position(|n| *n == p)).unwrap_or(0);
    }

    /// Writes the game's save into a new zip in `Saves`.
    fn export_save(&mut self) {
        let (Some(data), Some(share)) = (crate::save_share::data(), crate::save_share::share()) else {
            self.note = "本次启动未指定存档目录".to_owned();
            return;
        };
        let name = format!("save {}", crate::save_share::stamp());
        match crate::save_share::export(&data, &share, &name) {
            Ok(to) => {
                tracing::info!(to = %to.display(), "settings menu: save exported");
                self.note = truncate_to_cols(&format!("已导出至 Saves: {}.zip", shown_name(&name)), COLUMNS as usize);
                self.read_imports();
            }
            Err(e) => {
                tracing::warn!(error = %e, share = %share.display(), "settings menu: save not exported");
                self.note = if e.kind() == std::io::ErrorKind::NotFound {
                    "无可导出的存档: 游戏尚未产生存档"
                } else {
                    "导出失败: 无法写入游戏目录"
                }
                .to_owned();
            }
        }
    }

    /// Stages the save picked to be put in place at the next start, and starts the game again.
    fn import_save(&mut self) {
        let (Some(data), Some(share)) = (crate::save_share::data(), crate::save_share::share()) else {
            self.note = "本次启动未指定存档目录".to_owned();
            return;
        };
        let Some(name) = self.imports.get(self.import_at).cloned() else {
            self.note = "没有可导入的存档: 请先放入 Saves 文件夹".to_owned();
            return;
        };
        if let Err(e) = crate::save_share::stage(&data, &share, &name) {
            tracing::warn!(error = %e, name, "settings menu: save import not staged");
            self.note = if e.kind() == std::io::ErrorKind::NotFound {
                "导入失败: 该 ZIP 中未找到有效存档"
            } else {
                "导入失败: 该 ZIP 已损坏或不是有效存档"
            }
            .to_owned();
            return;
        }
        tracing::info!(name, "settings menu: save import staged; put in place at the next start");
        self.note.clear();
        self.restart_as(Then::Play, true);
        if !self.note.is_empty() {
            self.note = "存档已就绪，但自动重启失败，请立即手动关闭游戏".to_owned();
        }
    }

    /// Removes the settings file: the launcher's own settings at the next start.
    fn reset(&mut self) {
        if let Some(path) = settings_file() {
            self.reset_at(&path);
        } else {
            self.note = "找不到设置文件保存目录".to_owned();
        }
    }

    fn reset_at(&mut self, path: &Path) {
        if let Err(error) = std::fs::remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(path = %path.display(), %error, "settings menu: reset failed");
            self.note = "无法重置设置文件".to_owned();
            return;
        }
        self.note = "已重置，下次启动将恢复默认设置".to_owned();
    }

    /// Changes a setting and saves it at once.
    fn change_and_save(&mut self, i: usize, step: isize) {
        self.change(i, step);
        if self.save() && live(&ITEMS[i]) {
            self.note = "已保存并实时生效".to_owned();
        }
    }

    /// Closes the F1 menu and clears transient menu state.
    fn close_menu(&mut self) {
        crate::SETTINGS_MENU_OPEN.store(false, Ordering::Relaxed);
        crate::SETTINGS_MENU_WHEEL.store(0, Ordering::Relaxed);
        self.note.clear();
        self.picking = false;
        self.binds = None;
        self.last_cursor = None;
        self.changed = true;
    }

    /// Queries the foreground window cursor and maps it to swap-chain coordinates `(bx, by)`.
    fn cursor(&self) -> Option<(u32, u32)> {
        let (width, height) = self.backbuffer;
        if width == 0 || height == 0 {
            return None;
        }
        // SAFETY: plain window and cursor queries against the foreground window.
        unsafe {
            let hwnd = GetForegroundWindow();
            if hwnd.0.is_null() {
                return None;
            }
            let mut process = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut process));
            if process != std::process::id() {
                return None;
            }
            let mut pt = POINT::default();
            if GetCursorPos(&mut pt).is_err() || !ScreenToClient(hwnd, &mut pt).as_bool() {
                return None;
            }
            let mut rect = RECT::default();
            if GetClientRect(hwnd, &mut rect).is_err() {
                return None;
            }
            client_to_backbuffer(pt.x, pt.y, rect.right - rect.left, rect.bottom - rect.top, width, height)
        }
    }

    /// Maps swap-chain coordinates `(bx, by)` to the hit row and character column.
    fn hit_test(&self, pos: (u32, u32)) -> Option<BoxHit> {
        let (start_line, visible) = self.visible_layout();
        hit_test_menu_box(pos, self.backbuffer, start_line, &visible)
    }

    /// Updates hover selection only when the cursor actually moved (`!= last_cursor`).
    fn handle_hover(&mut self, cursor: Option<(u32, u32)>) -> Option<BoxHit> {
        if self.binds.as_ref().is_some_and(|b| b.waiting.is_some()) {
            return None;
        }
        let Some(pos) = cursor else {
            self.last_cursor = None;
            return None;
        };
        let hit = self.hit_test(pos);
        if self.last_cursor != Some(pos) {
            self.last_cursor = Some(pos);
            if let Some(hit) = hit {
                let row_changed = if self.picking {
                    let changed = self.import_at != hit.row;
                    self.import_at = hit.row;
                    changed
                } else if let Some(b) = self.binds.as_mut() {
                    let changed = b.at != hit.row;
                    b.at = hit.row;
                    changed
                } else {
                    let changed = self.at != hit.row;
                    self.at = hit.row;
                    changed
                };
                if row_changed {
                    if [CONFIRM_PRELOAD, CONFIRM_CLEAR, CONFIRM_IMPORT].contains(&self.note.as_str()) {
                        self.note.clear();
                    }
                    self.changed = true;
                }
            }
        }
        hit
    }

    /// Runs Enter / Left-Click logic in `picking` mode for the selected `import_at`.
    fn activate_pick(&mut self, confirmed: bool) {
        if self.import_at >= self.imports.len() {
            self.picking = false;
            self.note.clear();
        } else if !confirmed {
            self.note = CONFIRM_IMPORT.to_owned();
        } else {
            self.import_save();
        }
    }

    /// Runs Enter / Left-Click logic for main-menu action index `action` (`0..ACTIONS.len()`).
    fn activate_action(&mut self, action: usize, confirmed: bool) {
        match action {
            SAVE_RESTART => {
                if self.save() {
                    self.restart(Then::Play);
                }
            }
            SAVE_NEXT => {
                self.save();
            }
            SAVE_QUIT => {
                if self.save() {
                    tracing::info!("settings menu: saved, closing the game");
                    // Ended at once, as a restart ends it (`restart_as` says why).
                    // SAFETY: this process, with nothing of its own left to save.
                    #[cfg(windows)]
                    unsafe {
                        use windows_sys::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
                        TerminateProcess(GetCurrentProcess(), 0);
                    }
                    std::process::exit(0);
                }
            }
            PRELOAD if !confirmed => self.note = CONFIRM_PRELOAD.to_owned(),
            PRELOAD => {
                if self.save() {
                    self.restart(Then::Preload);
                }
            }
            CLEAR if !confirmed => self.note = CONFIRM_CLEAR.to_owned(),
            CLEAR => {
                if self.save() {
                    self.restart(Then::ClearShaders);
                }
            }
            RESET => self.reset(),
            EXPORT => self.export_save(),
            IMPORT => {
                self.read_imports();
                self.import_at = 0;
                self.picking = true;
            }
            _ => self.close_menu(),
        }
    }

    /// Handles a Left-Click at optional box hit `hit`.
    fn handle_left_click(&mut self, hit: Option<BoxHit>) {
        if self.binds.as_ref().is_some_and(|b| b.waiting.is_some()) {
            return;
        }
        let confirmed = [CONFIRM_PRELOAD, CONFIRM_CLEAR, CONFIRM_IMPORT].contains(&self.note.as_str());
        if confirmed {
            self.note.clear();
        }
        let Some(hit) = hit else {
            if confirmed {
                self.changed = true;
            }
            return;
        };
        if self.picking {
            self.import_at = hit.row;
            self.activate_pick(confirmed);
        } else if let Some(b) = self.binds.as_mut() {
            b.at = hit.row;
            if hit.row == binds::ROWS.len() {
                self.binds = None;
                self.note.clear();
            } else if binds::ROWS.get(hit.row).is_some_and(|(name, _)| *name == binds::SENSITIVITY) {
                let step = if hit.col <= 30 { -1 } else { 1 };
                self.note = match b.sensitivity(step) {
                    Some(v) => format!("鼠标灵敏度: {v}"),
                    None => "无法保存 bindings.ini".to_owned(),
                };
            } else if let Some((_, label)) = binds::ROWS.get(hit.row) {
                b.listen();
                self.note = truncate_to_cols(&format!("请按下键盘或鼠标按键: {label}"), COLUMNS as usize);
            }
        } else if hit.row < ITEMS.len() {
            self.at = hit.row;
            if ITEMS[hit.row].var == BINDS {
                match binds::Binds::open() {
                    Some(b) => {
                        self.binds = Some(b);
                        self.note.clear();
                    }
                    None => BINDS_OFF.clone_into(&mut self.note),
                }
            } else {
                self.change_and_save(hit.row, setting_step(hit.row, hit.col));
            }
        } else {
            self.at = hit.row;
            self.activate_action(hit.row - ITEMS.len(), confirmed);
        }
        self.changed = true;
    }

    /// Handles a Right-Click while the menu is open (back from binds/picking, or close main menu).
    fn handle_right_click(&mut self) {
        if self.binds.as_ref().is_some_and(|b| b.waiting.is_some()) {
            return;
        }
        if self.binds.take().is_some() {
            self.note.clear();
            self.changed = true;
        } else if self.picking {
            self.picking = false;
            self.note.clear();
            self.changed = true;
        } else {
            self.close_menu();
        }
    }

    /// Steps selection by `notches` wheel clicks (positive = up, negative = down).
    fn scroll(&mut self, notches: i32) {
        if notches == 0 || self.binds.as_ref().is_some_and(|b| b.waiting.is_some()) {
            return;
        }
        let dir = if notches > 0 { -1 } else { 1 };
        let count = notches.unsigned_abs().min(64);
        for _ in 0..count {
            if self.picking {
                let n = self.imports.len() + 1;
                self.import_at = (self.import_at as isize + dir).rem_euclid(n as isize) as usize;
            } else if let Some(b) = self.binds.as_mut() {
                let n = binds::ROWS.len() + 1;
                b.at = (b.at as isize + dir).rem_euclid(n as isize) as usize;
            } else {
                self.at = self.step(dir);
            }
        }
        if [CONFIRM_PRELOAD, CONFIRM_CLEAR, CONFIRM_IMPORT].contains(&self.note.as_str()) {
            self.note.clear();
        }
        self.changed = true;
    }

    /// A frame was presented: the keys, mouse clicks, cursor hover, and wheel notches since the last one.
    pub(super) fn frame(&mut self) {
        self.warmup();
        let (pressed, generation) = {
            let mut keys = MENU_KEYS.lock().unwrap_or_else(|e| e.into_inner());
            (std::mem::take(&mut *keys), PAD_GENERATION.load(Ordering::Relaxed))
        };
        let was_open = Self::open();
        if !was_open && pressed.is_empty() {
            return;
        }
        let toggles = pressed.iter().filter(|key| matches!(key, MenuKey::Pad(VK_F1))).count();
        let cursor = if was_open { self.cursor() } else { None };
        let mut pending_hit = if was_open { self.handle_hover(cursor) } else { None };
        for event in pressed {
            let vk = match event {
                MenuKey::Keyboard(vk) => vk,
                MenuKey::Pad(vk) if focused() && generation == PAD_GENERATION.load(Ordering::Acquire) => vk,
                MenuKey::Pad(_) => continue,
            };
            let open = Self::open();
            // Esc in the key bindings: a wait for a key ends, else back to the settings.
            if open && vk == VK_ESCAPE && let Some(b) = self.binds.as_mut() {
                if b.waiting.take().is_none() {
                    self.binds = None;
                }
                self.note.clear();
                self.changed = true;
                pending_hit = cursor.and_then(|pos| self.hit_test(pos));
                continue;
            }
            // Esc in the list of saves goes back to the settings.
            if open && self.picking && vk == VK_ESCAPE {
                self.picking = false;
                self.note.clear();
                self.changed = true;
                pending_hit = cursor.and_then(|pos| self.hit_test(pos));
                continue;
            }
            if vk == VK_F1 || (open && vk == VK_ESCAPE) {
                if !open && vk == VK_F1 {
                    crate::SETTINGS_MENU_OPEN.store(true, Ordering::Relaxed);
                    crate::SETTINGS_MENU_WHEEL.store(0, Ordering::Relaxed);
                    self.note.clear();
                    self.picking = false;
                    self.binds = None;
                    self.read_imports();
                    if let Some(i) = ITEMS.iter().position(|item| item.var == "VICTORY_VEHICLE_AUTO_CENTER") {
                        self.values[i] = if get(ITEMS[i].var) == "1" { "1" } else { "" }.to_owned();
                    }
                    self.last_cursor = self.cursor();
                    self.changed = true;
                } else {
                    self.close_menu();
                }
                pending_hit = None;
                continue;
            }
            if !open {
                continue;
            }
            if vk == VK_LBUTTON {
                self.handle_left_click(pending_hit);
                pending_hit = cursor.and_then(|pos| self.hit_test(pos));
                continue;
            }
            if vk == VK_RBUTTON {
                self.handle_right_click();
                pending_hit = cursor.and_then(|pos| self.hit_test(pos));
                continue;
            }
            // Only an Enter right after the first one starts a preload, a clearing or an import
            // (any other key clears the note, so the line picked is the one the note is about).
            let confirmed = [CONFIRM_PRELOAD, CONFIRM_CLEAR, CONFIRM_IMPORT].contains(&self.note.as_str());
            if confirmed {
                self.note.clear();
            }
            if self.picking {
                let n = self.imports.len() + 1;
                match vk {
                    VK_UP => self.import_at = (self.import_at + n - 1) % n,
                    VK_DOWN => self.import_at = (self.import_at + 1) % n,
                    VK_RETURN => self.activate_pick(confirmed),
                    _ => {}
                }
                self.changed = true;
                pending_hit = cursor.and_then(|pos| self.hit_test(pos));
                continue;
            }
            if let Some(b) = self.binds.as_mut() {
                let n = binds::ROWS.len() + 1;
                let sensitivity = binds::ROWS.get(b.at).is_some_and(|(name, _)| *name == binds::SENSITIVITY);
                if b.waiting.is_none() {
                    match vk {
                        VK_UP => b.at = (b.at + n - 1) % n,
                        VK_DOWN => b.at = (b.at + 1) % n,
                        VK_RETURN if b.at == binds::ROWS.len() => self.binds = None,
                        VK_LEFT | VK_RIGHT if sensitivity => {
                            self.note = match b.sensitivity(if vk == VK_LEFT { -1 } else { 1 }) {
                                Some(v) => format!("鼠标灵敏度: {v}"),
                                None => "无法保存 bindings.ini".to_owned(),
                            };
                        }
                        VK_RETURN if !sensitivity => {
                            let label = binds::ROWS[b.at].1;
                            b.listen();
                            self.note = truncate_to_cols(&format!("请按下键盘或鼠标按键: {label}"), COLUMNS as usize);
                        }
                        _ => {}
                    }
                }
                self.changed = true;
                pending_hit = cursor.and_then(|pos| self.hit_test(pos));
                continue;
            }
            match vk {
                VK_UP => self.at = self.step(-1),
                VK_DOWN => self.at = self.step(1),
                VK_LEFT if self.at < ITEMS.len() => self.change_and_save(self.at, -1),
                VK_RIGHT if self.at < ITEMS.len() => self.change_and_save(self.at, 1),
                VK_RETURN if ITEMS.get(self.at).is_some_and(|i| i.var == BINDS) => match binds::Binds::open() {
                    Some(b) => {
                        self.binds = Some(b);
                        self.note.clear();
                    }
                    None => BINDS_OFF.clone_into(&mut self.note),
                },
                VK_RETURN if self.at < ITEMS.len() => self.change_and_save(self.at, 1),
                VK_RETURN => self.activate_action(self.at - ITEMS.len(), confirmed),
                _ => {}
            }
            self.changed = true;
            pending_hit = cursor.and_then(|pos| self.hit_test(pos));
        }
        if Self::open() {
            let notches = crate::take_settings_menu_wheel_notches();
            if notches != 0 {
                self.scroll(notches);
            }
        }
        if toggles != 0 {
            PAD_TOGGLES.fetch_sub(toggles, Ordering::Release);
        }
        self.hear_binding();
    }

    /// Records the copy of the box onto `back` (in the copy-destination state).
    pub(super) fn draw(&mut self, host: &Host, list: &HostList, back: &ID3D12Resource, (width, height): (u32, u32), format: DXGI_FORMAT) {
        // A failed making of the buffers gives up on this picture only: a
        // resize (or a format change) tries again, so one transient
        // failure does not take the menu and the frame-rate line away for
        // the run.
        let scale = (height / 540).max(1);
        if self.failed && self.failed_at == Some((format, scale)) {
        self.backbuffer = (width, height);
        self.scale = scale;
            return;
        }
        // Closed: the frame-rate line in the top left corner, if it is wanted and there is a rate.
        let open = Self::open();
        let line = if open { None } else { fps_line() };
        if !open && line.is_none() {
            return;
        }
        // Our own copies are not part of a recorded frame (the recorder is in diagnostics builds).
        #[cfg(feature = "diagnostics")]
        let _ours = crate::replay::record::unrecorded();
        if self.buffers.as_ref().is_none_or(|b| (b.format, b.scale) != (format, scale)) {
            std::mem::forget(self.buffers.take());
            self.buffers = Buffers::new(host, format, scale);
            self.failed = self.buffers.is_none();
            self.failed_at = self.failed.then_some((format, scale));
            self.changed = true;
        }
        if self.painted != line {
            self.painted = line.clone();
            self.changed = true;
        }
        let lines = if self.changed { Some(line.as_ref().map_or_else(|| self.lines(), |l| vec![l.clone()])) } else { None };
        let Some(buffers) = &mut self.buffers else { return };
        if let Some(lines) = lines {
            self.changed = false;
            buffers.write(&lines);
        }
        // The whole box in the middle, or of it the first line's part in the corner.
        let (cw, ch) = cell_px(scale);
        let rim = rim_px(scale);
        let (w, h) = match &line {
            Some(l) => (display_width(l) as u32 * cw + 2 * rim, ch + 2 * rim),
            None => size(scale),
        };
        let (w, h) = (w.min(width), h.min(height));
        let (x, y) = if line.is_some() { (0, 0) } else { ((width - w) / 2, (height - h) / 2) };
        let list = &list.list;
        // SAFETY: an open list and live resources; the box lies within both.
        unsafe {
            if std::mem::take(&mut buffers.fresh) {
                if std::mem::replace(&mut buffers.used, true) {
                    crate::barstat::rb(list, &[transition(&buffers.card, D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                }
                list.CopyResource(&buffers.card, &buffers.uploads[buffers.turn].0);
                crate::barstat::rb(list, &[transition(&buffers.card, D3D12_RESOURCE_STATE_COPY_DEST, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
            }
            let from = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(&buffers.card),
                Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                    PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                        Offset: 0,
                        Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: size(scale).0, Height: size(scale).1, Depth: 1, RowPitch: buffers.pitch },
                    },
                },
            };
            let to = D3D12_TEXTURE_COPY_LOCATION {
                pResource: std::mem::transmute_copy(back),
                Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 },
            };
            let part = D3D12_BOX { left: 0, top: 0, front: 0, right: w, bottom: h, back: 1 };
            list.CopyTextureRegion(&to, x, y, 0, &from, Some(&part));
        }
    }
}

/// The mouse and keyboard bindings (`bindings.ini`, F1's MOUSE AND KEYBOARD) as KEY BINDINGS
/// edits them: a line's keys replaced by the one pressed, written at once.
mod binds {
    use std::path::PathBuf;
    use std::sync::atomic::Ordering::Relaxed;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;

    pub(super) const SENSITIVITY: &str = "Sensitivity";
    /// The name in the file, and on the line.
    pub(super) const ROWS: [(&str, &str); 21] = [
        ("MoveUp", "向前移动"),
        ("MoveDown", "向后移动"),
        ("MoveLeft", "向左移动"),
        ("MoveRight", "向右移动"),
        ("RT", "RT (射击 / 加速)"),
        ("LT", "LT (瞄准 / 刹车)"),
        ("A", "A (确认 / 跳跃)"),
        ("B", "B (返回 / 取消)"),
        ("X", "X"),
        ("Y", "Y (上车 / 下车)"),
        ("LB", "LB"),
        ("RB", "RB"),
        ("LS", "按下左摇杆 (L3)"),
        ("RS", "按下右摇杆 (R3)"),
        ("Menu", "菜单键 (Menu)"),
        ("View", "视图键 (View)"),
        ("DpadUp", "十字键 上"),
        ("DpadDown", "十字键 下"),
        ("DpadLeft", "十字键 左"),
        ("DpadRight", "十字键 右"),
        (SENSITIVITY, "鼠标灵敏度"),
    ];

    pub(super) struct Binds {
        file: PathBuf,
        text: String,
        pub(super) at: usize,
        /// Waiting for a key: what was held when the wait began (it must be let go first).
        pub(super) waiting: Option<[bool; 256]>,
    }

    impl Binds {
        /// The file the game was started with (VICTORY_MNK_BINDINGS), if any.
        pub(super) fn open() -> Option<Binds> {
            Self::read(PathBuf::from(std::env::var_os("VICTORY_MNK_BINDINGS")?))
        }

        /// The bindings in `file`, if it reads.
        pub(super) fn read(file: PathBuf) -> Option<Binds> {
            let text = std::fs::read_to_string(&file).ok()?;
            Some(Binds { file, text, at: 0, waiting: None })
        }

        #[cfg(test)]
        pub(super) fn of(text: &str) -> Binds {
            Binds { file: PathBuf::new(), text: text.to_owned(), at: 0, waiting: None }
        }

        /// What the file sets `name` to, upper case ("" if nothing).
        pub(super) fn value(&self, name: &str) -> String {
            self.text.lines().find_map(|l| setting(l, name)).map(|v| v.trim().to_ascii_uppercase()).unwrap_or_default()
        }

        /// `name` set to `value` (its first line replaced, others of it dropped), written.
        /// What the list shows changes only once the file took it: the text was changed first,
        /// so after a write that failed (a read-only file, a folder gone, a full disk) the list
        /// showed a key the game did not use, under COULD NOT SAVE, and the next line that did
        /// save wrote that key with it.
        pub(super) fn set(&mut self, name: &str, value: &str) -> bool {
            let text = with(&self.text, name, value);
            let written = std::fs::write(&self.file, &text).is_ok();
            if written {
                self.text = text;
                crate::MNK_BINDINGS_CHANGED.fetch_add(1, Relaxed);
            }
            written
        }

        /// The sensitivity a step up or down (0.015 each), written; the new value.
        pub(super) fn sensitivity(&mut self, step: isize) -> Option<String> {
            let now = self.value(SENSITIVITY).parse::<f32>().ok().filter(|v| v.is_finite() && *v > 0.0).unwrap_or(0.135);
            let next = format!("{:.3}", (now + 0.015 * step as f32).clamp(0.015, 1.5));
            self.set(SENSITIVITY, &next).then_some(next)
        }

        pub(super) fn listen(&mut self) {
            self.waiting = Some(held());
        }

        /// While waiting: a key or mouse button pressed since (not Esc, which cancels, nor F1).
        pub(super) fn heard(&mut self) -> Heard {
            self.heard_from(super::focused(), held)
        }

        /// [`Binds::heard`]'s rule, with `ours` (a window of ours is in front) and the keys held
        /// now given. `GetAsyncKeyState` answers for the whole desktop, not for our window: the
        /// menu's own keys are only counted while we are in front (`watch_keys`), but a wait for
        /// a key went on after Alt+Tab or a click on another window, and the next key typed or
        /// button clicked there was written to `bindings.ini`. So a wait ends, with the line as
        /// it was, as soon as we are not in front, before any key is asked for.
        pub(super) fn heard_from(&mut self, ours: bool, held: impl FnOnce() -> [bool; 256]) -> Heard {
            let Some(was) = self.waiting.as_mut() else { return Heard::Nothing };
            if !ours {
                self.waiting = None;
                return Heard::Lost;
            }
            let now = held();
            let key = (1..255).find(|&vk| now[vk] && !was[vk] && !matches!(vk, 0x1B | 0x70)).map(|vk| vk as u8);
            *was = now;
            match key {
                Some(vk) => {
                    self.waiting = None;
                    Heard::Key(vk)
                }
                None => Heard::Nothing,
            }
        }
    }

    /// What a frame of [`Binds::heard`] came to.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Heard {
        /// Not waiting, or nothing pressed yet.
        Nothing,
        /// This key or mouse button: the wait is over.
        Key(u8),
        /// Another program is in front: the wait is over and nothing is bound.
        Lost,
    }

    fn held() -> [bool; 256] {
        let mut down = [false; 256];
        for (vk, d) in down.iter_mut().enumerate().skip(1).take(254) {
            // SAFETY: a plain query.
            *d = unsafe { GetAsyncKeyState(vk as i32) } < 0;
        }
        down
    }

    /// The value of a `name = value` line (case aside), comments cut.
    fn setting<'a>(line: &'a str, name: &str) -> Option<&'a str> {
        let (k, v) = line.split('#').next()?.split_once('=')?;
        k.trim().eq_ignore_ascii_case(name).then_some(v)
    }

    fn with(text: &str, name: &str, value: &str) -> String {
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let mut out: Vec<String> = Vec::new();
        let mut done = false;
        for line in text.lines() {
            if setting(line, name).is_some() {
                if !done {
                    out.push(format!("{name} = {value}"));
                    done = true;
                }
                continue;
            }
            out.push(line.to_owned());
        }
        if !done {
            out.push(format!("{name} = {value}"));
        }
        out.join(end) + end
    }

    /// A key as the bindings file names it (what the input module reads).
    pub(super) fn name(vk: u8) -> String {
        match vk {
            b'A'..=b'Z' | b'0'..=b'9' => (vk as char).to_string(),
            1 => "Mouse1".into(),
            2 => "Mouse2".into(),
            4 => "Mouse3".into(),
            5 => "Mouse4".into(),
            6 => "Mouse5".into(),
            8 => "Backspace".into(),
            9 => "Tab".into(),
            13 => "Enter".into(),
            16 => "Shift".into(),
            17 => "Ctrl".into(),
            18 => "Alt".into(),
            32 => "Space".into(),
            37 => "Left".into(),
            38 => "Up".into(),
            39 => "Right".into(),
            40 => "Down".into(),
            _ => format!("0x{vk:02X}"),
        }
    }

    #[cfg(test)]
    pub(super) fn edited(text: &str, name: &str, value: &str) -> String {
        with(text, name, value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Held by the tests that set where [`settings_file`] points: they run in one process.
    static SETTINGS_FILE_ENV: Mutex<()> = Mutex::new(());

    fn test_env_lock() -> std::sync::MutexGuard<'static, ()> {
        SETTINGS_FILE_ENV.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every setting says what it does under the list, in lines that fit the box.
    #[test]
    fn every_line_says_what_it_does() {
        use super::{
            ABOUT_CLOSE, ABOUT_RESET, ABOUT_SAVE_NEXT, ABOUT_SAVE_RESTART, COLUMNS, ITEMS, about_item, display_width,
        };
        let fits = |line: &str| {
            assert!(display_width(line) <= COLUMNS as usize, "too wide ({}): {line}", display_width(line));
        };
        for item in ITEMS {
            let about = about_item(item.var);
            assert!(!about[0].is_empty(), "{} ({}) says nothing", item.label, item.var);
            about.iter().for_each(|l| fits(l));
        }
        for about in [ABOUT_SAVE_RESTART, ABOUT_SAVE_NEXT, ABOUT_RESET, ABOUT_CLOSE] {
            about.iter().for_each(|l| fits(l));
        }
    }

    fn settings_test_menu() -> Menu {
        let started = vec![String::new(); ITEMS.len()];
        let mut values = started.clone();
        values[0] = "1".to_owned();
        Menu {
            launched: started.clone(), started, values, at: 0, note: String::new(), changed: true, painted: None,
            buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false,
            binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None,
        }
    }

    #[test]
    fn failed_settings_replace_keeps_the_previous_file() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("victory-settings.txt");
        let original = b"VICTORY_EXTRA_SWITCH=keep\r\n";
        std::fs::write(&file, original).unwrap();
        // Allow ordinary writes. Deny deletion or replacement while this handle is open.
        let shared = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(&file)
            .unwrap();

        let mut menu = settings_test_menu();
        assert!(!menu.save_to(&file));
        assert_eq!(menu.note, "无法保存设置文件");
        assert_ne!(menu.started[0], menu.values[0]);
        assert_eq!(std::fs::read(&file).unwrap(), original);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);

        drop(shared);
        assert!(menu.save_to(&file));
        assert_eq!(menu.started, menu.values);
        let saved = std::fs::read_to_string(&file).unwrap();
        assert!(saved.contains("VICTORY_EXTRA_SWITCH=keep\r\n"));
        assert!(saved.contains(&format!("{}=1\r\n", ITEMS[0].var)));
    }

    #[test]
    fn failed_settings_read_keeps_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("victory-settings.txt");
        let original = [0xff];
        std::fs::write(&file, original).unwrap();

        let mut menu = settings_test_menu();
        assert!(!menu.save_to(&file));
        assert_eq!(std::fs::read(&file).unwrap(), original);
    }

    #[test]
    fn reset_settings_reports_errors_and_accepts_missing_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("victory-settings.txt");
        let mut menu = settings_test_menu();

        menu.reset_at(&file);
        assert_eq!(menu.note, "已重置，下次启动将恢复默认设置");

        std::fs::write(&file, b"VICTORY_TEST=1\r\n").unwrap();
        menu.reset_at(&file);
        assert_eq!(menu.note, "已重置，下次启动将恢复默认设置");
        assert!(!file.exists());

        std::fs::create_dir(&file).unwrap();
        menu.reset_at(&file);
        assert_eq!(menu.note, "无法重置设置文件");
        assert!(file.is_dir());
    }

    #[test]
    fn gray_shadow_lift_is_live_and_saved_as_a_percentage() {
        struct Restore(Vec<(&'static str, Option<std::ffi::OsString>)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                for (key, value) in &self.0 {
                    // SAFETY: restore the two variables changed by this Windows-only test.
                    unsafe {
                        match value {
                            Some(value) => std::env::set_var(key, value),
                            None => std::env::remove_var(key),
                        }
                    }
                }
            }
        }
        // Declared before `_restore`: the variables are put back while it is still held.
        let _env = SETTINGS_FILE_ENV.lock().unwrap_or_else(|e| e.into_inner());
        let _restore = Restore(["VICTORY_MENU_FILE", "VICTORY_SHADOW_LIFT"].map(|key| (key, std::env::var_os(key))).into());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("victory-settings.txt");
        // SAFETY: the focused test runs serially; Windows serializes environment access.
        unsafe {
            std::env::set_var("VICTORY_MENU_FILE", &file);
            std::env::remove_var("VICTORY_SHADOW_LIFT");
        }
        let row = ITEMS.iter().position(|i| i.var == "VICTORY_SHADOW_LIFT").unwrap();
        let values: Vec<String> = ITEMS.iter().map(|i| get(i.var)).collect();
        let mut menu = Menu { started: values.clone(), launched: values.clone(), values, at: row, note: String::new(), changed: true, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        assert_eq!(shown_value(&ITEMS[row], ""), "0% (关闭)");
        assert!(live(&ITEMS[row]));
        for percent in 1..=10 {
            menu.change_and_save(row, 1);
            // The same value reader feeds every newly recorded composition.
            assert!((crate::compose::shadow_lift() - percent as f32 * 0.03).abs() < 0.000001);
            assert_eq!(menu.note, "已保存并实时生效");
            let saved = std::fs::read_to_string(&file).unwrap();
            assert!(saved.lines().any(|line| line == format!("VICTORY_SHADOW_LIFT={}", menu.values[row])));
        }
        assert!(menu.lines().iter().any(|line| line.contains("100% (最大)") && line.contains("实时")));
        menu.change_and_save(row, 1);
        assert_eq!(crate::compose::shadow_lift(), 0.0);
        assert!(std::fs::read_to_string(&file).unwrap().contains("VICTORY_SHADOW_LIFT=0\r\n"));
        menu.change_and_save(row, -1);
        assert_eq!(crate::compose::shadow_lift(), 0.3);
    }

    /// A mark that lands ends the warm-up; one that cannot (here, beside a
    /// file of the same name) does not: the launcher arms a new warm-up
    /// whenever no mark exists, and a restart without one would come back
    /// here for ever.
    #[test]
    fn a_mark_that_cannot_be_written_does_not_end_the_warm_up() {
        let dir = tempfile::tempdir().unwrap();
        let blocked = dir.path().join("a file");
        std::fs::write(&blocked, b"not a folder").unwrap();
        assert!(mark_written(&dir.path().join("warmed").join("mark")));
        assert!(!mark_written(&blocked.join("mark")));
    }

    #[test]
    fn preload_restart_preserves_paths_and_working_directory() {
        // A successful menu restart exits its process. Only the child takes that path.
        const RESULT: &str = "VICTORY_TEST_PRELOAD_RESTART_RESULT";
        if std::env::var_os(RESULT).is_some() {
            let mut menu = Menu::new();
            menu.restart(Then::Preload);
            panic!("restart returned: {}", menu.note);
        }

        let tmp = tempfile::tempdir().unwrap();
        let original = tmp.path().join("Launcher 雪");
        let game_dir = tmp.path().join("Game directory");
        std::fs::create_dir(&original).unwrap();
        std::fs::create_dir(&game_dir).unwrap();
        let play = original.join("Player’s launcher.ps1");
        let title = game_dir.join("Player’s game.exe");
        let result = tmp.path().join("result.txt");
        std::fs::write(original.join("launcher.txt"), "").unwrap();
        std::fs::write(
            &play,
            r#"param([string]$Exe)
[IO.File]::WriteAllLines($env:VICTORY_TEST_PRELOAD_RESTART_RESULT, [string[]]@(
    $Exe, $env:VICTORY_PRELOAD, (Test-Path -LiteralPath '.\launcher.txt')
))
"#,
        )
        .unwrap();
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg(std::thread::current().name().unwrap())
            .current_dir(game_dir)
            .env(RESULT, &result)
            .env("VICTORY_MENU_PLAY", play)
            .env("VICTORY_MENU_EXE", &title)
            .env("VICTORY_MENU_ARGS", "-Exe $env:VICTORY_MENU_EXE")
            .env("VICTORY_MENU_CWD", original)
            .env_remove("VICTORY_PRELOAD")
            .status()
            .unwrap();
        assert!(status.success(), "menu process exited with {status}");
        let began = std::time::Instant::now();
        loop {
            if let Ok(text) = std::fs::read_to_string(&result)
                && text.ends_with('\n')
            {
                assert_eq!(
                    text.lines().collect::<Vec<_>>(),
                    [title.to_str().unwrap(), "1", "True"]
                );
                break;
            }
            assert!(
                began.elapsed() < std::time::Duration::from_secs(30),
                "the restarted launcher did not report"
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[test]
    fn selection_marker_is_filled_without_changing_value_brackets() {
        let lines = ["> >".to_owned(), "  >".to_owned()];
        let scale = 2;
        let (width, height) = size(scale);
        let pitch = (width * 4).next_multiple_of(256) as usize;
        let format = DXGI_FORMAT_R8G8B8A8_UNORM;
        let black = colours(format).unwrap()[0];
        let buf = painted(&lines, scale, format, pitch);
        assert_eq!(buf.len(), pitch * height as usize);
        let (cw, ch) = cell_px(scale);
        let rim = rim_px(scale);
        let at = |x: u32, y: u32| &buf[y as usize * pitch + x as usize * 4..][..4];
        // Leading '>' on row 0 paints bright pixels in column 0; row 1 column 0 stays black.
        let row0_lit = (0..ch).any(|dy| (0..cw).any(|dx| at(rim + dx, rim + dy) != black));
        let row1_lit = (0..ch).any(|dy| (0..cw).any(|dx| at(rim + dx, rim + ch + dy) != black));
        assert!(row0_lit);
        assert!(!row1_lit);
    }

    #[test]
    fn a_change_is_saved_at_once_however_the_game_was_started() {
        let _guard = test_env_lock();
        let home = std::env::temp_dir().join(format!("victory-menu-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        // SAFETY: the other tests that set these take the same lock (`test_env_lock`).
        unsafe {
            std::env::remove_var("VICTORY_MENU_FILE");
            std::env::set_var("VICTORY_HOME", &home);
        }
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        let dlss = ITEMS.iter().position(|i| i.var == "VICTORY_MENU_DLSS").expect("in the menu");
        menu.change_and_save(dlss, 1);
        let text = std::fs::read_to_string(home.join("victory-settings.txt")).expect("saved without a save line");
        assert!(text.contains("VICTORY_MENU_DLSS=quality"), "{text}");
        assert_eq!(menu.note, "已保存，使用 victory.exe 启动游戏时生效");
        // A later start may have no NVIDIA files. An unrelated F1 edit must merge with
        // the settings on disk, even if that launcher showed DLSS as off.
        menu.values[dlss] = "off".to_owned();
        let fps = ITEMS.iter().position(|i| i.var == "VICTORY_MENU_FPS").expect("in the menu");
        menu.values[fps] = "120".to_owned();
        menu.started = menu.values.clone();
        menu.change_and_save(fps, 1);
        let text = std::fs::read_to_string(home.join("victory-settings.txt")).unwrap();
        assert!(text.lines().any(|line| line == "VICTORY_MENU_DLSS=quality"));
        assert!(text.lines().any(|line| line == "VICTORY_MENU_FPS=60"));

        // A value set by hand, picked again after a save, is written again as it was.
        let ambient = ITEMS.iter().position(|i| i.var == "VICTORY_AMBIENT").expect("in the menu");
        menu.values[ambient] = "constant:0.25".to_owned();
        menu.launched = menu.values.clone();
        menu.started = menu.values.clone();
        menu.change_and_save(ambient, 1);
        menu.change_and_save(ambient, -1);
        let text = std::fs::read_to_string(home.join("victory-settings.txt")).unwrap();
        assert!(text.lines().any(|line| line == "VICTORY_AMBIENT=constant:0.25"), "{text}");
        // A launcher's choice back to NOT SET leaves no line of its own.
        let console = ITEMS.iter().position(|i| i.var == CONSOLE).expect("in the menu");
        menu.values[console].clear();
        menu.launched = menu.values.clone();
        menu.started = menu.values.clone();
        menu.change_and_save(console, 1);
        menu.change_and_save(console, -1);
        let text = std::fs::read_to_string(home.join("victory-settings.txt")).unwrap();
        assert!(!text.contains(CONSOLE), "{text}");

        // Every note fits the box.
        for note in [menu.note.as_str(), "已保存并实时生效", "已保存，将在下次启动时生效", "找不到设置文件保存目录"] {
            assert!(display_width(note) <= COLUMNS as usize, "{note}");
        }
        let _ = std::fs::remove_dir_all(&home);
    }

    #[test]
    fn every_line_fits_and_every_character_has_a_picture() {
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        for at in 0..ITEMS.len() + ACTIONS.len() {
            menu.at = at;
            for line in menu.lines() {
                assert!(display_width(&line) <= COLUMNS as usize, "too wide ({}): {line}", display_width(&line));
            }
        }
    }

    #[test]
    fn the_link_is_always_right_under_the_note() {
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        for note in ["", "已保存"] {
            menu.note = note.to_owned();
            for at in 0..ITEMS.len() + ACTIONS.len() {
                menu.at = at;
                let lines = menu.lines();
                assert_eq!(lines.len(), LINES as usize);
                let n = lines.len();
                assert!(lines[n - 2].starts_with("* = 已修改") || lines[n - 2] == note, "{}", lines[n - 2]);
                assert_eq!(lines[n - 1], REPO);
                // What a preload costs, and what MFG Unlocker is, is said while it is picked, and only then.
                let about = &lines[n - 5..n - 2];
                if at == ITEMS.len() + PRELOAD {
                    assert_eq!(about, ABOUT_PRELOAD);
                } else if at == ITEMS.len() + CLEAR {
                    assert_eq!(about, ABOUT_CLEAR);
                } else if at == ITEMS.len() + EXPORT {
                    assert_eq!(about, ABOUT_EXPORT);
                } else if at == ITEMS.len() + IMPORT {
                    assert_eq!(about, ABOUT_IMPORT);
                } else if at < ITEMS.len() && ITEMS[at].var == MFG {
                    assert_eq!(about, ABOUT_MFG);
                } else if at < ITEMS.len() && ITEMS[at].var == S_RES {
                    assert_eq!(about, ABOUT_S_RES);
                } else if at < ITEMS.len() && ITEMS[at].var == FORCE_MFG {
                    assert_eq!(about, ABOUT_FORCE_MFG);
                } else if at < ITEMS.len() && ITEMS[at].var == "VICTORY_SHADOW_LIFT" {
                    assert_eq!(about, ABOUT_SHADOW_LIFT);
                } else if at < ITEMS.len() {
                    // DLSS and FRAME GENERATION may show their own notes instead.
                    if !matches!(ITEMS[at].var, DLSS | FRAMEGEN) {
                        assert_eq!(about, about_item(ITEMS[at].var));
                    }
                } else if at == ITEMS.len() + SAVE_RESTART {
                    assert_eq!(about, ABOUT_SAVE_RESTART);
                } else if at == ITEMS.len() + SAVE_NEXT {
                    assert_eq!(about, ABOUT_SAVE_NEXT);
                } else if at == ITEMS.len() + SAVE_QUIT {
                    assert_eq!(about, ABOUT_SAVE_QUIT);
                } else if at == ITEMS.len() + RESET {
                    assert_eq!(about, ABOUT_RESET);
                } else {
                    assert_eq!(about, ABOUT_CLOSE);
                }
            }
        }
        assert_eq!(ACTIONS[PRELOAD], "预加载全部着色器 (将重启游戏)");
        assert!(display_width(CONFIRM_PRELOAD) <= COLUMNS as usize);
        assert_eq!(ACTIONS[CLEAR], "清理着色器缓存 (将重启游戏)");
        assert_eq!(ACTIONS[RESET], "重置全部设置为默认");
        assert_eq!(ACTIONS[EXPORT], "导出当前存档 (保存至游戏目录 Saves)");
        assert_eq!(ACTIONS[IMPORT], "导入存档 (从 Saves 文件夹选择)");
        let pick = [PICK_TITLE, PICK_HELP, PICK_NONE, PICK_BACK, CONFIRM_IMPORT, "导入失败: 该 ZIP 已损坏或不是有效存档"];
        for line in ABOUT_EXPORT.iter().chain(&ABOUT_IMPORT).chain(&ABOUT_PICK).chain(&ABOUT_CLEAR).chain(&pick).chain(&[CONFIRM_CLEAR]) {
            assert!(display_width(line) <= COLUMNS as usize, "{line}");
        }
        assert!(ABOUT_MFG.iter().all(|l| display_width(l) <= COLUMNS as usize));
        assert!(ABOUT_FORCE_MFG.iter().all(|l| display_width(l) <= COLUMNS as usize));
        for line in ABOUT_NO_DLSS {
            assert!(display_width(line) <= COLUMNS as usize, "{line}");
        }
        // DLSS download instructions must not depend on the test process environment.
        let dlss = ITEMS.iter().position(|i| i.var == DLSS).expect("in the menu");
        menu.at = dlss;
        menu.values[dlss] = "quality".to_owned();

        let lines = menu.lines_with_streamline(false);
        assert_eq!(&lines[lines.len() - 5..lines.len() - 2], ABOUT_NO_DLSS);

        // With the files there, or with DLSS off: what DLSS is.
        let lines = menu.lines_with_streamline(true);
        assert_eq!(&lines[lines.len() - 5..lines.len() - 2], about_item(DLSS));

        menu.values[dlss] = "off".to_owned();
        for configured in [false, true] {
            let lines = menu.lines_with_streamline(configured);
            assert_eq!(&lines[lines.len() - 5..lines.len() - 2], about_item(DLSS));
        }
        assert_eq!(ITEMS.iter().filter(|i| i.var == MFG).count(), 1);
        for line in ABOUT_FRAMEGEN_RESTART {
            assert!(display_width(line) <= COLUMNS as usize, "{line}");
        }
        let fg = ITEMS.iter().position(|i| i.var == FRAMEGEN).expect("in the menu");
        menu.at = fg;
        menu.values[fg] = "0".to_owned();
        menu.change(fg, 1);
        assert_eq!(menu.values[fg], "2");
        assert_eq!(menu.note, "开启帧生成需要重启游戏后生效");
        let lines = menu.lines();
        assert_eq!(&lines[lines.len() - 5..lines.len() - 2], ABOUT_FRAMEGEN_RESTART);
        menu.change(fg, -1);
        assert!(menu.note.is_empty());
        let lines = menu.lines();
        assert_eq!(&lines[lines.len() - 5..lines.len() - 2], about_item(FRAMEGEN));
    }

    #[test]
    fn the_picture_line_is_the_consoles() {
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        let at = |var: &str| ITEMS.iter().position(|i| i.var == var).expect("in the menu");
        let (console, x, s, dlss) = (at(CONSOLE), at(X_RES), at(S_RES), at(DLSS));
        let shown = |menu: &Menu, label: &str| menu.lines().iter().any(|l| l.contains(label));
        "series-x".clone_into(&mut menu.values[console]);
        assert!(shown(&menu, "Series X 画面分辨率") && !shown(&menu, "Series S 渲染分辨率"));
        // down from the console: the Series X line, never the hidden one
        menu.at = console;
        assert_eq!(menu.step(1), x);
        assert!(!menu.rows().contains(&s));
        "series-s".clone_into(&mut menu.values[console]);
        assert!(shown(&menu, "Series S 渲染分辨率") && !shown(&menu, "Series X 画面分辨率"));
        assert_eq!(menu.step(1), s);
        assert_eq!(menu.step(-1), console - 1);
        // the size and DLSS's mode follow each other on Series S
        "quality".clone_into(&mut menu.values[dlss]);
        "720".clone_into(&mut menu.values[s]);
        menu.change(s, 1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("626", "balanced"));
        menu.change(s, 1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("540", "performance"));
        menu.change(dlss, -2);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("720", "quality"));
        // DLSS off is 720, and 720 leaves it off; another size turns DLSS on at its mode
        menu.change(dlss, -1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("720", "off"));
        menu.change(s, -1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("360", "ultraperformance"));
        // no DLAA on Series S: no 1080, and the DLSS line goes past DLAA both ways
        assert!(ITEMS[s].values.iter().all(|(v, _)| *v != "1080"));
        menu.change(dlss, 1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("720", "off"));
        menu.change(dlss, -1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("360", "ultraperformance"));
        // Series X keeps DLAA; picked there, it is 720 at quality once the console is Series S
        "series-x".clone_into(&mut menu.values[console]);
        menu.change(dlss, 1);
        assert_eq!(menu.values[dlss], "dlaa");
        menu.change(console, 1);
        assert_eq!(menu.values[console], "series-s");
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("720", "quality"));
        "off".clone_into(&mut menu.values[dlss]);
        "626".clone_into(&mut menu.values[s]);
        menu.change(s, -1);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("720", "off"));
        menu.change(s, 2);
        assert_eq!((menu.values[s].as_str(), menu.values[dlss].as_str()), ("540", "performance"));
        menu.at = s;
        assert_eq!(&menu.lines()[menu.lines().len() - 5..menu.lines().len() - 2], ABOUT_S_RES);
        for line in ABOUT_S_RES {
            assert!(display_width(line) <= COLUMNS as usize, "{line}");
        }
    }

    #[test]
    fn key_bindings_are_shown_and_written() {
        let text = "# keys\r\nSensitivity = 0.135\r\nRT = Mouse1\r\nY = F # car\r\nY = G\r\n";
        let edited = binds::edited(text, "Y", "E");
        assert_eq!(edited, "# keys\r\nSensitivity = 0.135\r\nRT = Mouse1\r\nY = E\r\n");
        assert!(binds::edited("A = Shift\n", "LB", "Tab").ends_with("LB = Tab\n"));
        let b = binds::Binds::of(&edited);
        assert_eq!((b.value("rt").as_str(), b.value("Y").as_str(), b.value("LB").as_str()), ("MOUSE1", "E", ""));
        assert_eq!((binds::name(b'W'), binds::name(1), binds::name(0xA2)), ("W".to_owned(), "Mouse1".to_owned(), "0xA2".to_owned()));
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: Some(b), backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        let mut fixed = [BINDS_TITLE, BINDS_HELP, BINDS_BACK, BINDS_OFF, BINDS_LOST, "无法保存 bindings.ini", "鼠标灵敏度: 0.150"].map(str::to_owned).to_vec();
        fixed.extend(binds::ROWS.iter().map(|(_, l)| format!("请按下键盘或鼠标按键: {l}")));
        for at in 0..=binds::ROWS.len() {
            menu.binds.as_mut().expect("shown").at = at;
            let lines = menu.lines();
            assert_eq!(lines.len(), 3 + ROWS + 1 + 3 + 2);
            assert_eq!(&lines[lines.len() - 5..lines.len() - 2], ABOUT_BINDS);
            assert!(lines.iter().any(|l| l.starts_with('>')));
            fixed.extend(lines);
        }
        for line in fixed.iter().map(String::as_str).chain(ABOUT_BINDS) {
            assert!(display_width(line) <= COLUMNS as usize, "{line}");
        }
    }

    /// A wait for a key ends when another program comes in front, before any key is asked
    /// for: what is typed there is not bound, and the wait does not go on once we are back.
    #[test]
    fn a_wait_for_a_key_ends_when_the_window_is_not_in_front() {
        let pressed = |vk: usize| {
            let mut down = [false; 256];
            down[vk] = true;
            down
        };
        let mut b = binds::Binds::of("Y = F\n");
        // not waiting: nothing, in front or not, and no key is asked for
        assert_eq!(b.heard_from(false, || panic!("keys asked for with no wait")), binds::Heard::Nothing);
        // waiting and in front: Esc and F1 are not bound, the first other key is
        b.waiting = Some([false; 256]);
        assert_eq!(b.heard_from(true, || [false; 256]), binds::Heard::Nothing);
        assert_eq!(b.heard_from(true, || pressed(0x1B)), binds::Heard::Nothing);
        assert!(b.waiting.is_some());
        assert_eq!(b.heard_from(true, || pressed(usize::from(b'E'))), binds::Heard::Key(b'E'));
        assert!(b.waiting.is_none());
        // waiting, and another program in front: over, with no key asked for
        b.waiting = Some([false; 256]);
        assert_eq!(b.heard_from(false, || panic!("keys asked for while not in front")), binds::Heard::Lost);
        assert!(b.waiting.is_none(), "the wait went on");
        // back in front: a key pressed now is not bound
        assert_eq!(b.heard_from(true, || panic!("keys asked for after the wait ended")), binds::Heard::Nothing);
        assert_eq!(b.value("Y"), "F");
    }

    #[test]
    fn values_cycle_both_ways() {
        let mut menu = Menu { values: ITEMS.iter().map(|i| i.values[0].0.to_owned()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        let n = ITEMS[0].values.len();
        for _ in 0..n {
            menu.change(0, 1);
        }
        assert_eq!(menu.values[0], ITEMS[0].values[0].0);
        menu.change(0, -1);
        assert_eq!(menu.values[0], ITEMS[0].values[n - 1].0);
    }

    #[test]
    fn a_value_set_by_hand_stays_in_the_cycle_both_ways() {
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: 0, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: Vec::new(), import_at: 0, picking: false, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        let ambient = ITEMS.iter().position(|i| i.var == "VICTORY_AMBIENT").expect("in the menu");
        let listed = ITEMS[ambient].values;
        for own in ["1.5", "constant:0.25"] {
            own.clone_into(&mut menu.values[ambient]);
            menu.launched = menu.values.clone();
            for step in [1, -1] {
                let mut seen = Vec::new();
                for _ in 0..=listed.len() {
                    menu.change(ambient, step);
                    seen.push(menu.values[ambient].clone());
                }
                let mut round: Vec<&str> = listed.iter().map(|(v, _)| *v).collect();
                if step < 0 {
                    round.reverse();
                }
                round.push(own);
                assert_eq!(seen, round, "step {step}");
            }
        }
    }

    #[test]
    fn vehicle_auto_center_zero_is_normalized_to_off() {
        let item = ITEMS.iter().find(|i| i.var == "VICTORY_VEHICLE_AUTO_CENTER").expect("in the menu");
        assert_eq!(shown_value(item, ""), "关闭");
        assert_eq!(shown_value(item, "1"), "开启");
        // SAFETY: isolated env var check inside menu unit tests.
        let prev = std::env::var_os("VICTORY_VEHICLE_AUTO_CENTER");
        unsafe { std::env::set_var("VICTORY_VEHICLE_AUTO_CENTER", "0") };
        let menu = Menu::new();
        let idx = ITEMS.iter().position(|i| i.var == "VICTORY_VEHICLE_AUTO_CENTER").unwrap();
        assert_eq!(menu.values[idx], "");
        assert_eq!(menu.started[idx], "");
        assert_eq!(shown_value(item, &menu.values[idx]), "关闭");
        unsafe {
            match prev {
                Some(v) => std::env::set_var("VICTORY_VEHICLE_AUTO_CENTER", v),
                None => std::env::remove_var("VICTORY_VEHICLE_AUTO_CENTER"),
            }
        }
    }

    #[test]
    fn a_shared_save_name_is_shown_in_letters_the_menu_has() {
        let names = vec!["save 2026-11-27 23-45-10.zip".to_owned(), "我的存档 100% [\u{e9}] 超级无敌长长长长长名字测试.zip".to_owned()];
        let mut menu = Menu { values: ITEMS.iter().map(|_| String::new()).collect(), started: Vec::new(), launched: Vec::new(), at: ITEMS.len() + IMPORT, note: String::new(), changed: false, painted: None, buffers: None, failed: false, failed_at: None, imports: names, import_at: 0, picking: true, binds: None, backbuffer: (0, 0), scale: 1, last_cursor: None };
        menu.started = menu.values.clone();
        let check = |menu: &Menu| {
            let lines = menu.lines();
            assert_eq!(lines.len(), LINES as usize);
            assert_eq!(lines[lines.len() - 1], REPO);
            assert_eq!(&lines[lines.len() - 5..lines.len() - 2], ABOUT_PICK);
            for line in &lines {
                assert!(display_width(line) <= COLUMNS as usize, "{line}");
            }
            lines
        };
        let lines = check(&menu);
        assert!(lines.iter().any(|l| l == "> save 2026-11-27 23-45-10.zip"), "{lines:?}");
        assert!(lines.iter().any(|l| l == &format!("  {PICK_BACK}")), "{lines:?}");
        menu.import_at = 1;
        check(&menu);
        menu.import_at = 2;
        assert!(check(&menu).iter().any(|l| l == &format!("> {PICK_BACK}")));
        // Many saves: the list scrolls and the box keeps its size.
        menu.imports = (0..50).map(|i| format!("save {i}.zip")).collect();
        for at in [0, 25, 49, 50] {
            menu.import_at = at;
            let lines = check(&menu);
            let picked = if at == 50 { format!("> {PICK_BACK}") } else { format!("> save {at}.zip") };
            assert!(lines.contains(&picked), "{at}: {lines:?}");
        }
        menu.imports.clear();
        menu.import_at = 0;
        let lines = check(&menu);
        assert!(lines.iter().any(|l| l == PICK_NONE));
        assert!(lines.iter().any(|l| l == &format!("> {PICK_BACK}")));
    }

    #[test]
    fn a_restart_asks_its_start_for_what_it_was_picked_for() {
        assert_eq!(Then::Play.switch(), "");
        assert_eq!(Then::Preload.switch(), "$env:VICTORY_PRELOAD='1'; ");
        assert_eq!(Then::ClearShaders.switch(), "$env:VICTORY_CLEAR_SHADERS='1'; ");
    }

    fn blank_menu() -> Menu {
        let values: Vec<String> = ITEMS.iter().map(|i| i.values[0].0.to_owned()).collect();
        Menu {
            started: values.clone(),
            launched: values.clone(),
            values,
            at: 0,
            note: String::new(),
            changed: false,
            painted: None,
            buffers: None,
            failed: false,
            failed_at: None,
            imports: Vec::new(),
            import_at: 0,
            picking: false,
            binds: None,
            backbuffer: (1920, 1080),
            scale: 2,
            last_cursor: None,
        }
    }

    fn cell_center(width: u32, height: u32, line: usize, col: u32) -> (u32, u32) {
        let scale = (height / 540).max(1);
        let (cw, ch) = cell_px(scale);
        let rim = rim_px(scale);
        let (w, h) = size(scale);
        let (w, h) = (w.min(width), h.min(height));
        let (box_x, box_y) = ((width - w) / 2, (height - h) / 2);
        let bx = box_x + rim + col * cw + cw / 2;
        let by = box_y + rim + line as u32 * ch + ch / 2;
        (bx, by)
    }

    fn with_temp_settings_file<F: FnOnce(&std::path::Path)>(f: F) {
        let _guard = test_env_lock();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("victory-settings.txt");
        let prev_file = std::env::var_os("VICTORY_MENU_FILE");
        let prev_home = std::env::var_os("VICTORY_HOME");
        // SAFETY: serialized via `test_env_lock()`.
        unsafe {
            std::env::set_var("VICTORY_MENU_FILE", &file);
            std::env::remove_var("VICTORY_HOME");
        }
        f(&file);
        // SAFETY: serialized via `test_env_lock()`.
        unsafe {
            match prev_file {
                Some(v) => std::env::set_var("VICTORY_MENU_FILE", v),
                None => std::env::remove_var("VICTORY_MENU_FILE"),
            }
            match prev_home {
                Some(v) => std::env::set_var("VICTORY_HOME", v),
                None => std::env::remove_var("VICTORY_HOME"),
            }
        }
    }

    #[test]
    fn client_to_backbuffer_maps_and_rejects_out_of_bounds() {
        assert_eq!(client_to_backbuffer(0, 0, 1280, 720, 1920, 1080), Some((0, 0)));
        assert_eq!(client_to_backbuffer(640, 360, 1280, 720, 1920, 1080), Some((960, 540)));
        assert_eq!(client_to_backbuffer(1279, 719, 1280, 720, 1920, 1080), Some((1918, 1078)));
        assert_eq!(client_to_backbuffer(-1, 10, 1280, 720, 1920, 1080), None);
        assert_eq!(client_to_backbuffer(1280, 10, 1280, 720, 1920, 1080), None);
        assert_eq!(client_to_backbuffer(10, 720, 1280, 720, 1920, 1080), None);
        assert_eq!(client_to_backbuffer(0, 0, 0, 720, 1920, 1080), None);
        assert_eq!(client_to_backbuffer(0, 0, 1280, 720, 0, 1080), None);
    }

    #[test]
    fn hit_test_menu_box_handles_headers_rim_scrolled_rows_and_hidden_console_row() {
        let mut menu = blank_menu();
        let (w, h) = (1920, 1080);
        // Outside box, inside rim, header lines (0..3), and footer lines return None.
        let (box_w, box_h) = size(2);
        let (box_x, box_y) = ((w - box_w) / 2, (h - box_h) / 2);
        assert_eq!(menu.hit_test((box_x - 1, box_y + 10)), None);
        assert_eq!(menu.hit_test((box_x + 2, box_y + 2)), None);
        assert_eq!(menu.hit_test(cell_center(w, h, 0, 5)), None);
        assert_eq!(menu.hit_test(cell_center(w, h, 2, 5)), None);
        assert_eq!(menu.hit_test(cell_center(w, h, 3 + ROWS, 5)), None);

        // Hidden Series S/X picture row: Series X shows X_RES and omits S_RES; Series S does the reverse.
        let console_idx = ITEMS.iter().position(|i| i.var == CONSOLE).unwrap();
        let x_idx = ITEMS.iter().position(|i| i.var == X_RES).unwrap();
        let s_idx = ITEMS.iter().position(|i| i.var == S_RES).unwrap();
        "series-x".clone_into(&mut menu.values[console_idx]);
        menu.at = x_idx;
        let (_, visible_x) = menu.visible_layout();
        let x_slot = visible_x.iter().position(|&r| r == x_idx).unwrap();
        assert!(!visible_x.contains(&s_idx));
        assert_eq!(
            menu.hit_test(cell_center(w, h, 3 + x_slot, 30)),
            Some(BoxHit { row: x_idx, col: 30 })
        );
        // Next visual line after x_slot skips s_idx cleanly.
        assert_eq!(
            menu.hit_test(cell_center(w, h, 3 + x_slot + 1, 10)),
            Some(BoxHit { row: s_idx + 1, col: 10 })
        );

        "series-s".clone_into(&mut menu.values[console_idx]);
        menu.at = s_idx;
        let (_, visible_s) = menu.visible_layout();
        let s_slot = visible_s.iter().position(|&r| r == s_idx).unwrap();
        assert!(!visible_s.contains(&x_idx));
        assert_eq!(
            menu.hit_test(cell_center(w, h, 3 + s_slot, 32)),
            Some(BoxHit { row: s_idx, col: 32 })
        );

        // Scrolled view (`first > 0`): line 3 maps to the scrolled first row, not row 0.
        menu.at = ITEMS.len() + 2;
        let (start_line, visible_scrolled) = menu.visible_layout();
        assert_eq!(start_line, 3);
        assert!(visible_scrolled[0] > 0);
        assert_eq!(
            hit_test_menu_box(cell_center(w, h, 3, 12), (w, h), start_line, &visible_scrolled),
            Some(BoxHit { row: visible_scrolled[0], col: 12 })
        );
        assert_eq!(
            hit_test_menu_box(cell_center(w, h, 3 + ROWS - 1, 4), (w, h), start_line, &visible_scrolled),
            Some(BoxHit { row: visible_scrolled[ROWS - 1], col: 4 })
        );
    }

    #[test]
    fn hover_updates_selection_only_when_cursor_moves() {
        let mut menu = blank_menu();
        let pos_row3 = cell_center(1920, 1080, 3 + 3, 10);
        // First movement onto row 3 selects it.
        menu.handle_hover(Some(pos_row3));
        assert_eq!(menu.at, 3);
        assert!(menu.changed);

        // Stationary cursor must NOT override keyboard Up/Down.
        menu.changed = false;
        menu.at = menu.step(1);
        assert_eq!(menu.at, 4);
        menu.handle_hover(Some(pos_row3));
        assert_eq!(menu.at, 4);
        assert!(!menu.changed);

        // Moving within the same row preserves CONFIRM_PRELOAD; moving to another row clears it.
        menu.at = ITEMS.len() + PRELOAD;
        let (_, visible) = menu.visible_layout();
        let preload_slot = visible.iter().position(|&r| r == ITEMS.len() + PRELOAD).unwrap();
        let pos_a = cell_center(1920, 1080, 3 + preload_slot, 5);
        let pos_b = cell_center(1920, 1080, 3 + preload_slot, 15);
        menu.last_cursor = Some(pos_a);
        menu.note = CONFIRM_PRELOAD.to_owned();
        menu.handle_hover(Some(pos_b));
        assert_eq!(menu.at, ITEMS.len() + PRELOAD);
        assert_eq!(menu.note, CONFIRM_PRELOAD);

        let other_pos = cell_center(1920, 1080, 3 + preload_slot + 1, 5);
        menu.handle_hover(Some(other_pos));
        assert_ne!(menu.at, ITEMS.len() + PRELOAD);
        assert!(menu.note.is_empty());
    }

    #[test]
    fn left_click_cycles_setting_left_and_right_around_arrows() {
        with_temp_settings_file(|file| {
            let mut menu = blank_menu();
            // `DLSS` values are ["quality", "balanced", "performance", "dlaa", "off"].
            let dlss_idx = ITEMS.iter().position(|i| i.var == DLSS).unwrap();
            let pos_lt = cell_center(1920, 1080, 3 + dlss_idx, 30);
            let hit_lt = menu.hit_test(pos_lt);
            menu.handle_left_click(hit_lt);
            assert_eq!(menu.at, dlss_idx);
            assert_eq!(menu.values[dlss_idx], "off");

            let pos_gt = cell_center(1920, 1080, 3 + dlss_idx, 35);
            let hit_gt = menu.hit_test(pos_gt);
            menu.handle_left_click(hit_gt);
            assert_eq!(menu.values[dlss_idx], "quality");

            // Wide-label setting (`VICTORY_ASYNC_SUBMIT`).
            let async_idx = ITEMS.iter().position(|i| i.var == "VICTORY_ASYNC_SUBMIT").unwrap();
            menu.at = async_idx;
            let (_, visible) = menu.visible_layout();
            let slot = visible.iter().position(|&r| r == async_idx).unwrap();
            let lt_col = 2 + display_width(ITEMS[async_idx].label).max(27) as u32 + 1;
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + slot, lt_col)));
            assert_eq!(menu.values[async_idx], "1");
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + slot, lt_col + 5)));
            assert_eq!(menu.values[async_idx], "");
            assert!(file.exists());
        });
    }

    #[test]
    fn left_click_executes_actions_and_two_click_confirmation() {
        with_temp_settings_file(|file| {
            let mut menu = blank_menu();
            let dlss_idx = ITEMS.iter().position(|i| i.var == DLSS).unwrap();
            menu.values[dlss_idx] = "off".to_owned();
            menu.at = ITEMS.len() + SAVE_NEXT;
            let (_, visible) = menu.visible_layout();
            let save_slot = visible.iter().position(|&r| r == ITEMS.len() + SAVE_NEXT).unwrap();
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + save_slot, 8)));
            let saved = std::fs::read_to_string(file).unwrap();
            assert!(saved.contains("VICTORY_MENU_DLSS=off"), "{saved}");

            // RESET removes the settings file.
            let reset_row = ITEMS.len() + RESET;
            let reset_slot = visible.iter().position(|&r| r == reset_row).unwrap();
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + reset_slot, 8)));
            assert!(!file.exists());
            assert_eq!(menu.note, "已重置，下次启动将恢复默认设置");

            // EXPORT runs export_save.
            let export_row = ITEMS.len() + EXPORT;
            let export_slot = visible.iter().position(|&r| r == export_row).unwrap();
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + export_slot, 8)));
            assert_eq!(menu.note, "本次启动未指定存档目录");

            // PRELOAD requires two clicks without leaving the row.
            let preload_row = ITEMS.len() + PRELOAD;
            let preload_slot = visible.iter().position(|&r| r == preload_row).unwrap();
            let preload_hit = menu.hit_test(cell_center(1920, 1080, 3 + preload_slot, 8));
            menu.handle_left_click(preload_hit);
            assert_eq!(menu.note, CONFIRM_PRELOAD);
            assert!(!file.exists());
            // Second click confirms and saves (VICTORY_MENU_PLAY is unset in test).
            menu.handle_left_click(preload_hit);
            assert_eq!(menu.note, "已保存，请手动重新启动启动器");

            // IMPORT enters picking mode.
            let import_row = ITEMS.len() + IMPORT;
            let import_slot = visible.iter().position(|&r| r == import_row).unwrap();
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + import_slot, 8)));
            assert!(menu.picking);

            // CLOSE sets SETTINGS_MENU_OPEN to false.
            menu.picking = false;
            crate::SETTINGS_MENU_OPEN.store(true, Ordering::Relaxed);
            let close_row = ITEMS.len() + CLOSE;
            menu.at = close_row;
            let (_, visible_end) = menu.visible_layout();
            let close_slot = visible_end.iter().position(|&r| r == close_row).unwrap();
            menu.handle_left_click(menu.hit_test(cell_center(1920, 1080, 3 + close_slot, 4)));
            assert!(!Menu::open());
        });
    }

    #[test]
    fn picking_mode_click_confirm_back_and_empty_layout() {
        let mut menu = blank_menu();
        menu.picking = true;
        menu.imports = vec!["save-a.zip".to_owned(), "save-b.zip".to_owned()];

        // First click on save-b sets CONFIRM_IMPORT.
        let hit_b = menu.hit_test(cell_center(1920, 1080, 4, 8));
        assert_eq!(hit_b, Some(BoxHit { row: 1, col: 8 }));
        menu.handle_left_click(hit_b);
        assert_eq!(menu.import_at, 1);
        assert_eq!(menu.note, CONFIRM_IMPORT);

        // Second click on save-b executes import_save().
        menu.handle_left_click(hit_b);
        assert_ne!(menu.note, CONFIRM_IMPORT);

        // Click on BACK TO THE SETTINGS exits picking mode.
        let hit_back = menu.hit_test(cell_center(1920, 1080, 5, 8));
        assert_eq!(hit_back, Some(BoxHit { row: 2, col: 8 }));
        menu.handle_left_click(hit_back);
        assert!(!menu.picking);
        assert!(menu.note.is_empty());

        // Empty imports list puts PICK_NONE at line 3 and PICK_BACK at line 4.
        menu.picking = true;
        menu.imports.clear();
        menu.import_at = 0;
        assert_eq!(menu.hit_test(cell_center(1920, 1080, 3, 8)), None);
        let hit_empty_back = menu.hit_test(cell_center(1920, 1080, 4, 8));
        assert_eq!(hit_empty_back, Some(BoxHit { row: 0, col: 8 }));
        menu.handle_left_click(hit_empty_back);
        assert!(!menu.picking);
    }

    #[test]
    fn right_click_exits_picking_or_closes_menu() {
        let _guard = test_env_lock();
        let mut menu = blank_menu();
        crate::SETTINGS_MENU_OPEN.store(true, Ordering::Relaxed);
        menu.picking = true;
        menu.note = CONFIRM_IMPORT.to_owned();
        menu.changed = false;

        menu.handle_right_click();
        assert!(!menu.picking);
        assert!(menu.note.is_empty());
        assert!(menu.changed);
        assert!(Menu::open());

        menu.note = "SAVED".to_owned();
        menu.changed = false;
        menu.handle_right_click();
        assert!(!Menu::open());
        assert!(menu.note.is_empty());
        assert!(menu.changed);
    }

    #[test]
    fn wheel_scroll_steps_selection_and_drains_notches() {
        let _guard = test_env_lock();
        crate::SETTINGS_MENU_WHEEL.store(0, Ordering::Relaxed);
        crate::SETTINGS_MENU_OPEN.store(false, Ordering::Relaxed);
        crate::push_settings_menu_wheel(120);
        assert_eq!(crate::take_settings_menu_wheel_notches(), 0);

        crate::SETTINGS_MENU_OPEN.store(true, Ordering::Relaxed);
        crate::push_settings_menu_wheel(60);
        assert_eq!(crate::take_settings_menu_wheel_notches(), 0);
        crate::push_settings_menu_wheel(120);
        assert_eq!(crate::take_settings_menu_wheel_notches(), 1);
        crate::push_settings_menu_wheel(60);
        assert_eq!(crate::take_settings_menu_wheel_notches(), 1);
        crate::push_settings_menu_wheel(-240);
        assert_eq!(crate::take_settings_menu_wheel_notches(), -2);
        crate::SETTINGS_MENU_OPEN.store(false, Ordering::Relaxed);

        let mut menu = blank_menu();
        menu.note = CONFIRM_PRELOAD.to_owned();
        menu.scroll(-2);
        assert_eq!(menu.at, 2);
        assert!(menu.note.is_empty());
        assert!(menu.changed);
        menu.scroll(1);
        assert_eq!(menu.at, 1);

        menu.picking = true;
        menu.imports = vec!["a.zip".to_owned(), "b.zip".to_owned()];
        menu.import_at = 0;
        menu.scroll(1);
        assert_eq!(menu.import_at, 2);
        menu.scroll(-1);
        assert_eq!(menu.import_at, 0);
    }

    /// A key that could not be written to `bindings.ini` is not shown as the line's key, and
    /// is not written later with another line's; one that was written is shown.
    #[test]
    fn a_binding_is_shown_only_once_its_file_took_it() {
        use std::sync::atomic::Ordering::Relaxed;
        let dir = std::env::temp_dir().join(format!("victory-menu-binds-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("bindings.ini");
        std::fs::write(&file, "Y = F\nSensitivity = 0.135\n").unwrap();
        let mut b = binds::Binds::read(file.clone()).expect("reads");
        let count = crate::MNK_BINDINGS_CHANGED.load(Relaxed);
        // the folder is gone: nothing can be written
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(!b.set("Y", "E"));
        assert_eq!(b.value("Y"), "F", "a key that was not saved is shown");
        assert_eq!(b.sensitivity(1), None);
        assert_eq!(b.value(binds::SENSITIVITY), "0.135");
        assert_eq!(crate::MNK_BINDINGS_CHANGED.load(Relaxed), count, "the game was told to read the file again");
        // the folder is back: this line is written, without the ones that failed
        std::fs::create_dir_all(&dir).unwrap();
        assert!(b.set("LB", "Tab"));
        assert_eq!((b.value("LB").as_str(), b.value("Y").as_str()), ("TAB", "F"));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "Y = F\nSensitivity = 0.135\nLB = Tab\n");
        assert_eq!(crate::MNK_BINDINGS_CHANGED.load(Relaxed), count + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
