# 安全

## API 密钥认证

所有 API 端点需要通过以下方式认证：

1. **请求头**（Header）：`X-API-Key: <your-key>`
2. **Bearer**：`Authorization: Bearer <your-key>`

密钥与配置中的 `api.key` 字段比对。

## 外部目录权限

`external_dir_permissions` 配置控制引擎可访问的目录：

```toml
[tools]
external_dir_permissions = [
    { dir = "/project", write = true },
    { dir = "/tmp", write = true },
    { dir = "/home", write = false }
]
```

## 环境变量替换

配置值支持环境变量替换：

- `{env:VAR_NAME}` - 使用环境变量，缺失时报错
- `{env:VAR_NAME|default}` - 使用环境变量，带默认值回退
- `{env:VAR_NAME:}` - 使用环境变量，缺失时为空字符串

## 危险命令护栏（M2.2）

shell 执行除工具级权限判定外，还经过**命令内容护栏**（`detect_dangerous_shell_command`）。
命中以下保守模式时一律拒绝，**优先于 allow 规则与 `--yes`**（显式自动化授权不能绕过不可逆操作）：

- 根/家目录递归强删（`rm -rf /`、`rm -fr /*`、`rm -rf ~`）与 `rm --no-preserve-root`；
- 文件系统格式化（`mkfs.*`）、直接写块设备（`dd of=/dev/sdX`、重定向到 `/dev/nvme*` 等）；
- `chmod -R 777 /`；
- fork bomb；
- 下载内容直接管道执行（`curl/wget ... | sh`）；
- 系统关机/重启（`shutdown`/`reboot`/`poweroff`/`halt`/`init 0|6`）。

护栏为静态字符串分析：不展开变量、通配符或命令替换；不确定的形态不拦截，避免误伤日常开发命令
（如 `rm -rf /tmp/build`、`echo hi > /dev/null`、`dd ... of=/tmp/disk.img`）。
命中时审计记录 `decision=deny`、`source=rule:guardrail:<pattern>`、`resolved=guardrail-denied`。
工具执行轨（`PermissionChecker::require_shell_command`）与 CLI 轨（`require_command_with`、
`CliDevApprover`、TUI `shell::exec`）采用同一检测函数与审计口径。

## RBAC（基于角色的访问控制）

角色：`admin`、`user`、`viewer`、`guest`

| 角色 | 权限 |
|------|------------|
| admin | 完全访问 |
| user | 执行、读取、写入 |
| viewer | 只读 |
| guest | 仅健康检查 |

## 会话隔离

会话按会话 ID 隔离。每个会话维护：

- 独立的消息历史
- 独立的记忆上下文
- 独立的 DAG 执行状态

## 沙箱执行

WASM 沙箱为工具执行提供进程隔离：

- 通过 wasmtime 配置限制内存
- 基于燃料的指令限制
- 不允许访问允许目录之外的文件系统
- 无网络访问（除非明确授予）