#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#![allow(non_snake_case, non_camel_case_types)]

// Windows 重装恢复工具包（Win10 / Win11）：开始菜单/程序菜单、环境变量、个人文件夹迁移与系统盘瘦身
// 零第三方 crate、静态链接 CRT，发布为单个 exe，仅依赖 Windows 系统 DLL。

mod ffi;
mod util;
mod layout;
mod registry;
mod backup;
mod path;
mod migrate;
mod slim;
mod gui;
#[cfg(test)]
mod tests;

fn main() {
    gui::run();
}
