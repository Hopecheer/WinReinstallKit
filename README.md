# WinReinstallKit 工程知识文档（中文）

本目录收录本工程（Windows 10 / Windows 11 开始菜单布局、程序菜单、环境变量备份恢复工具）所涉及的全部技术与业务知识。引用自英文官方文档的内容均已按原意翻译并用中文表述。

## 文档索引

| 文档 | 内容 |
| --- | --- |
| [01-开始菜单布局知识.md](01-开始菜单布局知识.md) | Win10 / Win11 开始菜单布局的存储结构、文件格式、XML / JSON 布局定义、策略部署方式、微软官方迁移结论、Win10 → Win11 转换路径 |
| [02-程序菜单与快捷方式.md](02-程序菜单与快捷方式.md) | 当前用户 / 所有用户的程序菜单目录、快捷方式（.lnk）与 AUMID、备份与合并恢复算法及注意事项 |
| [03-环境变量与PATH.md](03-环境变量与PATH.md) | 用户 / 系统环境变量的注册表位置、类型、PATH 展开与校验、其他环境变量中绝对路径/全路径文件名的存在性验证、修改后的广播通知、删除无效 PATH 的安全算法 |
| [04-算法与实现审核.md](04-算法与实现审核.md) | 本工程各模块算法、备份目录结构、Win10→Win11 转换流水线、逐项审核结论、已修复缺陷、剩余风险与测试清单 |
| [05-详细代码审核报告.md](05-详细代码审核报告.md) | 4396 行源码逐模块审核结论、F14–F24 缺陷修复清单、剩余问题与 14 项测试验证（第 4 节已按后续改造标注修复状态） |
| [06-Win32原生GUI与单文件构建.md](06-Win32原生GUI与单文件构建.md) | 零第三方 crate 与静态 CRT 配置、MSVC 链接器冲突规避、Win32 FFI 规范、WM_COMMAND/WM_NOTIFY 消息路由、ListView 自定义绘制与 COLORREF、Unicode/STA、界面边界 |
| [07-注册表与备份底层机制.md](07-注册表与备份底层机制.md) | RegEnumValueW 两次调用协议与 ERROR_MORE_DATA 重试、值类型与原始字节保留、US-1F 记录格式、目录树复制与重解析点过滤、宿主刷新、安全快照边界、UAC 与 WM_SETTINGCHANGE |
| [08-堆栈深度与ABI专项审查.md](08-堆栈深度与ABI专项审查.md) | 最坏调用链压栈层数与栈余量、内存与 ABI 专项核验、补充修复 F25–F29、最终构建与依赖验证 |
| [09-异步化与界面体验改造.md](09-异步化与界面体验改造.md) | 后台工作线程与 PostMessageW 消息回传、防重入与日志 O(1) 追加、Per-Monitor V2 DPI 感知与 WM_SIZE 重排、文件属性与时间戳保留、F30–F38 小缺陷修复与保留设计边界 |
| [10-个人文件夹迁移.md](10-个人文件夹迁移.md) | 个人文件夹（桌面/文档/下载等 10 个 Known Folder）迁移到非系统盘：操作流程、GUID 列表、WIM 重装后重新关联、AppData 不建议迁移的原因、优缺点与风险分析、代码审核结论与测试 |
| [11-可靠性与容错性加固.md](11-可靠性与容错性加固.md) | F39–F52 加固清单、跨 FFI panic 隔离、延迟退出、注册表动态扩容、记录文件 V2 转义与原子写盘、ListView 行项绑定、目录遍历迭代化与堆栈深度复算、29 项测试验证 |
| [12-个人文件夹迁移与系统盘瘦身知识.md](12-个人文件夹迁移与系统盘瘦身知识.md) | 官方 Known Folder 重定向知识、系统盘瘦身的官方分层顺序（WinSxS / 休眠文件 / 页面文件 / 还原点 / 临时文件）、安全红线与常见误区 |
| [13-系统盘安全瘦身.md](13-系统盘安全瘦身.md) | 第四标签页“系统盘安全瘦身”：12 条清理规则表、受保护路径与重解析点防护、时间龄过滤、回收站/下载的不可恢复设计、与存储感知对比、GUI 接线与测试清单 |
| [13-全量代码审核报告.md](13-全量代码审核报告.md) | 8755 行全量审核：对照调研结论的符合性矩阵、F53–F66 缺陷清单（含 1 项 P0 环境变量劫持误删风险）、最坏调用链压栈层数与栈余量专项审查、测试覆盖缺口与修复优先级 |
| [14-UI布局与文本溢出修复.md](14-UI布局与文本溢出修复.md) | 控件遮挡根因（客户区基准偏差、STATIC 换行不裁剪、复选框长标签与动态摘要无上限）、AdjustWindowRectEx 与 WM_GETMINMAXINFO、四标签页重排、Win32 字体度量布局回归测试 |
| [15-F53至F66全部缺陷修复报告.md](15-F53至F66全部缺陷修复报告.md) | F53–F66 逐项修复：TEMP 劫持防护与规则白名单、目录按深度自底向上删除、延迟退出竞态、瘦身预估后台重扫、迁移事务日志与官方顺序、更新缓存非官方警示、流式清理与 TOCTOU 二次校验、堆栈深度复算、45 项测试验证 |
| [16-布局解析与注册表恢复区段审核报告.md](16-布局解析与注册表恢复区段审核报告.md) | A/B 区段三路并行审核：sub_keys 枚举控制流与恢复“先写后删”两处高危修复、backup_os_family 保守跨代判定、JSON 代理对合并、FFI/RegEnum 协议已验证清单、官方布局文档知识增补；第二/三轮累计修复 15 项（SecondaryTile 对齐、PATH 覆盖差集提示、数字实体、WaitForSingleObject、结构体补全、快照醒目警示、长路径 verbatim 前缀等），51 项测试验证，全部可行动项闭环 |
| [17-手工修改复核与模块化重构报告.md](17-手工修改复核与模块化重构报告.md) | 手工修改逐项复核：修复 WaitForSingleObject 缺 SYNCHRONIZE、LVITEMW 缺 3 字段、迁移校验顺序，确认长路径与快照警示已落地；main.rs 拆分为 10 个功能模块；堆栈深度与 ABI 复算、51 项测试与单文件 EXE 验证 |
| [18-模块化重构全量审核与修复报告.md](18-模块化重构全量审核与修复报告.md) | 11 模块重构后 4 路并行全量审核：高危修复（panic=abort 使 catch_unwind 失效、CDDS 常量偏移致红字自绘从未生效）、中危 M1–M9、低危 12 项修复、事务日志按 dir_name 防索引错位、误报澄清清单、52 项测试与 release 验证、工程改名 WinReinstallKit 与备份格式统一 V1（`#WRK-RECORDS-V1` / `WRK-MIG-JOURNAL-V1`）的路径说明 |
| [19-全量代码二次审核报告.md](19-全量代码二次审核报告.md) | 10,761 行全新独立审核（5 路并行子代理 + 主审逐条复核裁决）：P0 零、P1 四项（同代恢复 CloudStore 键先写后删自相矛盾、跨代提取无门控污染固定项、迁移崩溃回滚无法合并分散数据、崩溃+重装误指向空目录）、P2 十八项（记录头 CRLF 脆性、事务日志未校验头、延迟退出标志、单实例缺失、CRLF 日志显示、模态关闭重入等）、P3 约五十五项、误报剔除记录（LVITEMW 布局、ExpandEnvironmentStringsW 返回语义）、确认无误关键点、静态调用图与最坏 12 帧调用链栈余量、构建/依赖/遗留标识核查与测试缺口清单；P1 全部 4 项与 P2 共 18 项已全部修复落地（含 P2-15 static mut 迁移 thread_local，详见 21 号），各项附“修复状态”标注，57 项测试全绿验证 |
| [20-审核缺陷修复闭环报告.md](20-审核缺陷修复闭环报告.md) | 对 19 号报告 P1/P2/P3 逐项复核与修复闭环：P1 四项与 P2 十七项落地确认；本轮补齐 P2-17 系统版本未知保守判定、FORMAT=1 与 wrk-* 遗留标识统一、CRLF 记录头与坏日志头回归断言；P2-15 static mut 技术债保留说明（后被 21 号关闭）；57 项测试与单文件发布验证 |
| [21-Edition2024升级与static_mut迁移报告.md](21-Edition2024升级与static_mut迁移报告.md) | edition 2024 升级：extern 块加 unsafe（ffi/tests/util 共 9 处）、全部 static mut 迁移 thread_local!（with_app/with_app_ref/set_app_state 访问器 + Cell 句柄/标志，关闭 P2-15）、移除 static_mut_refs allow、消息分发集中 unsafe 上下文（wnd_proc_dispatch）、RefCell 重入铁律与测试迁移要点、57 项测试全绿与 release 构建验证 |
| [22-Edition2024升级全量重新审核报告.md](22-Edition2024升级全量重新审核报告.md) | 对 edition 2024 改造的独立全量重新审核：thread_local 线程边界与 52 处 RefCell 借用逐点核对（无嵌套借用 panic 路径）、模态重入与 catch_unwind 异常隔离、2024 语义变化核查、信息级发现 1 项（wnd_proc_dispatch 集中 allow）、13 帧最坏静态调用链与栈余量、57 项测试与单文件发布验证 |

## 工程一句话说明

本工程是一个 Rust / Win32 GUI 工具 `WinReinstallKit.exe`（Windows 重装恢复工具包）：源码按 10 个功能模块组织，零第三方 crate、静态链接 CRT、仅依赖 Windows 系统 DLL，发布为单个 exe；可备份与恢复开始菜单布局、程序菜单（当前用户 / 所有用户）、用户与系统环境变量，并支持 PATH 无效项扫描清理。备份清单记录来源系统代际，Win10 备份恢复到 Win11 时自动切换为“跨代兼容模式”，跳过不兼容的二进制布局，改为从备份提取固定项生成 Win11 可用的 `LayoutModification.json`。此外还提供“个人文件夹迁移”功能（默认目标 `D:\Users\<用户名>`，支持 WIM 重装后重新关联恢复）与“系统盘安全瘦身”功能（临时文件、更新缓存、浏览器缓存、回收站、下载等可控清理）。

## 知识领域总览

| 领域 | 覆盖文档 |
| --- | --- |
| Windows 10 / 11 开始菜单存储与布局格式（XML / JSON / CloudStore / start.bin / start2.bin / 策略） | 01 |
| 程序菜单目录树、.lnk 与 AUMID | 02 |
| 用户与系统环境变量、PATH 展开与无效项安全清理 | 03 |
| 固定项提取与跨代转换流水线、备份目录结构 | 04 |
| 全量逐模块代码审核与缺陷修复清单 | 05 |
| Rust 单文件 EXE 构建、Win32 原生 GUI 与消息机制 | 06 |
| 注册表 API、备份记录格式、安全快照、UAC 与广播 | 07 |
| 函数调用堆栈深度、内存与 ABI 专项审查 | 08 |
| 后台任务异步化、DPI 感知、控件重排、文件属性与时间戳保留 | 09 |
| 个人文件夹迁移、Known Folder 重定向、WIM 重装恢复、优缺点与风险分析 | 10 |
| 可靠性与容错性加固、跨 FFI 异常隔离、原子写盘、堆栈深度复算 | 11 |
| 系统盘瘦身官方知识（WinSxS / 休眠 / 页面文件 / 还原点） | 12 |
| 系统盘安全瘦身功能：临时/缓存/回收站/下载清理规则与安全设计 | 13 |
| 个人文件夹迁移与系统盘瘦身权威知识、官方红线与分层清理 | 12 |
| 全量代码审核、F53–F66 缺陷清单与堆栈深度专项审查 | 13 |
| UI 布局遮挡修复、DPI 客户区对齐、最小窗口尺寸与文本溢出回归测试 | 14 |
| F53–F66 全量缺陷修复、TEMP 劫持防护、迁移事务日志、流式清理与堆栈深度复算 | 15 |
| 布局解析 / 注册表恢复区段审核、跨代转换与恢复顺序高危修复、官方布局知识增补 | 16 |
| 手工修改复核、缺陷修复与 main.rs 多模块重构、堆栈深度复算 | 17 |

## 主要官方资料来源

以下页面为本工程知识依据（抓取日期：2026-12-26）。标题为原文含义的中文翻译：

1. Microsoft Learn：*Customize the Start layout*（自定义开始布局）
   - https://learn.microsoft.com/en-us/windows/configuration/customize-and-export-start-layout
   - 关键点：Win10 使用 `Export-StartLayout` 导出 XML，Win11 导出 JSON；`LayoutModification.json` 字段 `applyOnce` 仅在 Win11 24H2 + KB5062660 起生效；`ConfigureStartPins` CSP 适用于 Win11 21H2+，GPO 仅 24H2 + KB5062660 起提供。
2. Microsoft Learn：*Policy CSP - Start*（Start 策略 CSP）
   - https://learn.microsoft.com/en-us/windows/client-management/mdm/policy-csp-start
   - 关键点：`ConfigureStartPins`（Win11 21H2+，User/Device 均可，数据类型 string，内容为 JSON）；`StartLayout`（Win10 1607+，内容为 XML）。
3. Microsoft Learn：*Customize the Start layout*（Win10 OEM 版，开始布局 XML 参考）
   - https://learn.microsoft.com/en-us/windows-hardware/customize/desktop/customize-start-layout
   - 关键点：`start:Tile`、`start:DesktopApplicationTile`、`start:SecondaryTile`、`AppendGroup` 等元素用法与属性。
4. 社区调研（前序记录，非微软官方文档）：开源工具 Start2Tool 对 Win11 `start2.bin` 加密结构的分析——AES-256-CBC 加密的 UTF-8 JSON，密钥/IV 由文件内 FILETIME 经 MT19937 派生。此结论属于逆向/社区知识，不是微软公开文档，工程中仅用于理解格式差异，不用于直接改写 `start2.bin`。
5. Microsoft Learn：*SHSetKnownFolderPath function*（SHSetKnownFolderPath 函数）
   - https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shsetknownfolderpath
   - 关键点：用于重定向按用户（per-user）已知文件夹，不适用于 `FIXED` / `VIRTUAL` 类别。
6. Microsoft Learn：*SHGetKnownFolderPath function*（SHGetKnownFolderPath 函数）
   - https://learn.microsoft.com/en-us/windows/win32/api/shlobj_core/nf-shlobj_core-shgetknownfolderpath
   - 关键点：按 `KNOWNFOLDERID` 读取路径，返回内存需用 `CoTaskMemFree` 释放。
7. Microsoft Learn：*KNOWNFOLDERID*（已知文件夹 ID 列表）
   - https://learn.microsoft.com/en-us/windows/win32/shell/knownfolderid
   - 关键点：桌面、文档、下载等 10 个文件夹的 GUID 与类别定义。
8. Microsoft Learn：*Known Folders*（已知文件夹概述）
   - https://learn.microsoft.com/en-us/windows/win32/shell/known-folders
   - 关键点：已知文件夹的概念、类别与 Shell 重定向机制。
