# Requirements: agentctl TUI + Telegram Bot

## Overview

agentctl 目前是纯 CLI 工具，所有操作需要记住命令和参数。两个新 surface 要解决这个问题：
1. **TUI** — 本地交互式终端界面，不需要记命令，实时看状态
2. **Telegram Bot** — 远程管理 agents，手机上一键操作

核心用户问题：potato 不想记 `agentctl status`、`agentctl auth list`、`agentctl restart openclaw` 这些命令。他需要一个"打开就能用"的界面。

## Goals

### TUI (Feature 1)

- GOAL-1.1: `agentctl tui` 启动一个全屏终端界面，显示所有 agents 的实时状态（名称、运行状态、PID、uptime、CPU、内存），每 5 秒自动刷新
- GOAL-1.2: 用键盘方向键/j/k 选择 agent，按 Enter 进入该 agent 的详情面板
- GOAL-1.3: 在 agent 详情面板中可以看到：实时日志（tail -f）、健康状态、auth 信息、token 用量
- GOAL-1.4: 按 `s` 可以 start agent，按 `x` 可以 stop agent，按 `r` 可以 restart agent，操作前显示确认提示
- GOAL-1.5: 按 `/` 进入命令面板（command palette），输入关键词模糊匹配所有可用操作（类似 VS Code Cmd+P），回车执行
- GOAL-1.6: 命令面板列出所有 agentctl 子命令及其参数，不需要记任何命令名
- GOAL-1.7: 底部状态栏显示快捷键提示（q=quit, /=command, r=restart, Tab=切换面板等）
- GOAL-1.8: 按 `l` 或 Tab 切换到日志面板，实时显示选中 agent 的日志，支持 `a` 切换到所有 agent 的混合日志
- GOAL-1.9: 按 `h` 切换到 auth/health 面板，显示 auth pool 状态和健康检查结果
- GOAL-1.10: TUI 布局自适应终端大小，最小支持 80x24
- GOAL-1.11: 所有操作的结果（start/stop/restart/auth switch 等）在 TUI 内显示 toast 通知，不需要退出 TUI 看结果
- GOAL-1.12: 按 `?` 显示完整帮助覆盖层，列出所有快捷键和操作说明

### Telegram Bot (Feature 2)

- GOAL-2.1: `agentctl bot run` 启动一个 Telegram bot，使用 long polling 接收命令
- GOAL-2.2: Bot 响应以下斜杠命令：`/status`、`/health`、`/restart <agent>`、`/stop <agent>`、`/start <agent>`、`/logs <agent>`、`/usage`、`/auth`、`/help`
- GOAL-2.3: `/status` 返回所有 agents 的状态表格（名称、状态、PID、uptime），格式适配 Telegram（用 monospace 或 emoji）
- GOAL-2.4: `/restart <agent>` 执行 restart 后返回结果（成功/失败+原因），危险操作（stop）需要确认（inline keyboard "确认停止 X？"）
- GOAL-2.5: `/logs <agent>` 返回最近 20 行日志，支持 `/logs <agent> 50` 指定行数
- GOAL-2.6: `/auth` 显示 auth pool 状态，支持 `/auth use <name>` 切换 credential（附带 inline keyboard 确认）
- GOAL-2.7: Bot 只响应 `config.toml` 中配置的 `authorized_users` 列表中的 Telegram user ID，未授权用户的消息忽略并记日志
- GOAL-2.8: Bot 启动时发送 "agentctl bot online" 消息到配置的 chat_id
- GOAL-2.9: Bot 可以作为 daemon 运行（`agentctl bot run --daemon`），写 PID file 到 `~/.agentctl/bot.pid`
- GOAL-2.10: Bot 集成 monitor 功能 — 在 bot 运行时同时执行周期性健康检查，异常直接通过 bot 发送告警（复用现有 monitor 逻辑）
- GOAL-2.11: `/help` 返回所有可用命令和用法说明
- GOAL-2.12: Bot 支持自然语言指令匹配（可选）：发送 "重启 rustclaw" 等同于 `/restart rustclaw`

## Guards

- GUARD-1: TUI 不能阻塞主线程 — 所有 agent 操作（start/stop/restart/health check）在后台 task 中执行，UI 保持响应
- GUARD-2: Telegram Bot 的所有操作都需要鉴权检查，未授权用户绝对不能执行任何管理命令
- GUARD-3: 危险操作（stop agent、auth switch）在 TUI 中需要确认提示，在 Telegram 中需要 inline keyboard 确认
- GUARD-4: TUI panic 不能留下僵尸进程或终端处于异常状态 — 使用 panic hook 恢复终端
- GUARD-5: Bot 的 long polling 循环中任何单次请求失败不能导致整个 bot 崩溃 — 需要 graceful error handling + retry
- GUARD-6: TUI 和 Bot 都复用现有的 agentctl 核心逻辑（config、registry、platform、auth、health、logs），不重复实现

## Out of Scope

- Web UI / Dashboard（agentctl 是终端工具 + Telegram）
- Telegram bot webhook 模式（只用 long polling，不需要公网 IP）
- TUI 中编辑配置文件（用 `e` 快捷键打开 $EDITOR 即可）
- 多用户权限分级（v1 只有 authorized_users 的 allow list）
- Bot inline mode（不需要在其他聊天中 @bot）

## Dependencies

- **ratatui** (v0.29+) — TUI 框架，Rust 生态标准选择
- **crossterm** — 终端 backend（ratatui 需要）
- **现有 agentctl 代码** — 所有核心功能已实现，TUI 和 Bot 都是新的 "surface layer"
- **Telegram Bot API** — 已有 `reqwest` 依赖，不需要额外的 bot framework（保持轻量）
