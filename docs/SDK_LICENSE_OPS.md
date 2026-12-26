# 离线 License 校验与签名私钥保管（设计骨架）

> 状态：**设计骨架**（阶段 12 / C12）；私钥**绝不进入任何仓库、日志、CI 或聊天**；本文件仅描述流程，不含任何密钥材料。

## 1. 算法与格式

- 非对称签名：**Ed25519**（RFC 8032），离线验签，无网络请求、无遥测。
- 许可证载荷（JSON，Canonical 顺序）字段：`version`、`licensee`、`product`、`tier`、`features`（`max_connections`、`max_concurrent_sessions`、`watermark`、`sdk_modules`）、`issued_at`、`expires_at`、`grace_days`（默认 30）、`nonce`。
- 签发：`signature = Ed25519.Sign(private_key, canonical_json(payload))`；许可证文件包含 `payload` 与 base64 `signature` 与 `public_key_id`（不暴露私钥）。
- 核心内只内置**公钥**（或公钥哈希），按 `public_key_id` 选择；验签失败即拒绝，不回退。

## 2. 校验流程（骨架）

1. 解析载荷与签名 → 检查必填字段与长度上限 → Ed25519 验签（失败返回 `AURONEX_ERR_LICENSE_REQUIRED`）。
2. 检查 `product`/`tier` 与当前二进制匹配、时间有效性。
3. 若已过期但 `now <= expires_at + grace_days`：进入宽限期（功能位降级：只读/限连接，显示提醒，不联网）。
4. 超宽限期：拒绝 SDK 初始化（核心不提供任何功能位绕过口）；应用本体免费专有授权不受此影响。

## 3. 私钥生成与保管（SOP）

- 在**离线、干净、受控**机器上生成：`openssl genpkey -algorithm ED25519 -out auronex-license-private.pem`（私钥文件权限 0600）。
- **禁止**：私钥进 Git、进 CI Secrets（除非未来明确采用硬件/HSM 且经律师与维护者书面批准）、进 Docker 镜像、进聊天/邮件/云盘、进应用二进制。
- 推荐保管：离线加密介质（如 LUKS 加密 U 盘或硬件钱包/HSM）多份异地备份，仅在签发许可证时短时接入；签发环境离线。
- 公钥可提交到核心仓库用于验签（非秘密）；私钥丢失无法恢复已签发许可证的续签密钥，须轮换 `public_key_id`。

## 4. 功能位与免费档边界

- 免费档仅限应用本体（根 `LICENSE`），不含 SDK 二进制；功能位仅用于商用 SDK EULA 授权的产品。
- 功能位校验在核心内完成，外壳不得提供绕过或调试开关；0.1.0 内部候选不启用 SDK 许可校验（仅保留骨架与文档）。
