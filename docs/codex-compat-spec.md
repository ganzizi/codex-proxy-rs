# Codex + Grok Build 兼容性需求规格

## 1. 文档信息

| 项目 | 内容 |
| --- | --- |
| 日期 | 2026-12-05 |
| 状态 | 需求草案，待实现 |
| 适用网关 | codex-proxy-rs `3.61.1-rc.5`（上游 `9b08c3a`，当前部署未打应用补丁） |
| 部署地址 | `http://49.51.247.137:10303` |
| 模型 | `grok-4.7`、`grok-4.6` |
| 客户端 | Codex CLI `0.174.0`，`wire_api = "responses"` |
| 对照客户端 | Claude Code（经 new-api 使用 `grok-4.7`，当前正常） |

本规格只描述兼容性需求和验收标准，不包含已部署代码的修改。探索阶段没有改动 codex-proxy-rs 应用源码，所有实验都在本机 shim 和临时 Codex 配置中完成。

## 2. 背景与目标

当前 49 服务器上的 codex-proxy-rs 是上游最新版本，xAI 账号、代理链和 new-api 渠道均已可用。Claude Code 通过 new-api 调用 `grok-4.7` 正常，说明账号、模型和网关主链路是健康的。

Codex CLI 走 OpenAI Responses 协议，会发送一批 Codex 专有请求形态。纯上游网关把这些形态原样转发给 xAI Grok Build，导致一组稳定可复现的 4xx；其中自动压缩是 `namespace`、reasoning 回放和空 tools `tool_choice` 三个问题叠加的结果。目标是给出一份统一需求，让网关在不破坏 Claude Code、new-api 和上游合并能力的前提下，完整支持 Codex 的多轮工具调用、自动压缩和模型选择。

## 3. 测试环境与方法

### 3.1 环境

- 网关：`http://49.51.247.137:10303`，镜像为上游 `3.61.1-rc.5`，未打应用补丁。
- 账号：从 grok2api 重新导出的 100 个 `grok_build` 账号，全部 normal，代理链绑定 100 个。
- 出口：gost 代理链，推理走 resin 池，OAuth/refresh 直连 `auth.x.ai`。
- 中继：new-api `http://49.51.247.137:19393`，渠道指向 `http://172.18.0.1:10303`。
- Codex：`0.174.0`，临时 `CODEX_HOME`，`model = "grok-4.7"`，`model_context_window = 16000`，`model_auto_compact_token_limit = 8000`（压缩测试改用 8000/5000）。
- 本机 shim：`127.0.0.1:18080` 到 `18082`，记录 Codex 请求的 `tools`、`input`、`tool_choice` 形态，并按需剥离已知不兼容字段，用于逐层暴露下一个问题。shim 只是测试工具，不进入部署。

### 3.2 方法

1. 先让 Codex 直连 new-api 或网关，记录第一个 4xx。
2. 在 shim 中只修复当前这个 4xx，再跑同一个任务，暴露下一个 4xx。
3. 每轮记录 Codex 的 `tool_types`、`input_types`、`tool_choice`、`tools_count`、`reasoning.encrypted_content` 长度和上游错误原文。
4. 用 Claude Code 经 new-api 的正常调用作为对照组，确认问题只出现在 Codex 的 Responses 请求形态，不是账号或模型故障。

### 3.3 已执行的任务

| 任务 | 目的 | 结果 |
| --- | --- | --- |
| 创建并运行 `hello.py` | 最小多轮工具调用 | 剥离 `namespace` 和 `reasoning` 后成功 |
| 修复 `math_utils.py` 并新增测试 | 多轮读文件、改文件、执行命令 | 3 轮工具调用全部成功 |
| 低上下文压缩任务 | 触发 Codex 自动压缩 | 修复空 tools 的 `tool_choice` 后成功 |
| 东京天气查询 | 验证 `web_search` | 模型称没有该工具，改用 curl 后成功 |
| 命名空间探针 | 查看 `namespace` 内部结构 | 确认是 `multi_agent_v1` 子代理工具组 |
| 强制多次压缩 + 记忆保留 | 上下文 8000/自动压缩 5000，三次读文件 | 连续 4 个窗口，口令 `BANANA-42` 和 50/100/150 行结果保留 |
| 压缩分层隔离 | 只修 namespace、再修 reasoning、再修空 tools | 分别复现 namespace、compaction blob、tool_choice 三种 400 |
| 远端压缩探针 | `compaction_trigger`、`compaction` item、`/responses/compact` | 400 unknown item type、400 decrypt、404 |

## 4. 结论摘要

| ID | 问题 | 触发条件 | 当前结果 | 优先级 |
| --- | --- | --- | --- | --- |
| C1 | `namespace` 工具不被 xAI 接受 | Codex 发送 `multi_agent_v1` 工具组 | xAI 4xx，`unknown variant namespace` | P0 |
| C2 | 回放 `reasoning.encrypted_content` 失败 | 第二轮及以后回放上一轮 reasoning | xAI 400，`Could not decode the compaction blob` | P0 |
| C3 | 空 tools 仍带 `tool_choice` | Codex 自动压缩/摘要请求 | xAI 400，`A tool_choice was set on the request but no tools were specified` | P0 |
| C4 | 自动压缩（本地摘要）失败 | 上下文达到阈值，Codex 发 `request_kind=compaction`、零 tools、回放 reasoning | 先 400 compaction blob，剥离 reasoning 后 400 tool_choice；全修复后成功 | P0 |
| C5 | `web_search` 工具未被上游执行 | Codex 发送 `web_search` 工具 | 请求不报错，但模型称没有该工具 | P1 |
| C6 | `grok-4.6` 被目录门禁挡住 | 请求 `grok-4.6` | 404，`Model unavailable for this API key` | P1 |
| C7 | Codex 模型元数据缺失 | 未配置 `model_catalog_json` | Codex 警告 `Model metadata for grok-4.7 not found` | P2 |
| C8 | new-api 渠道 503 | 账号凭据过期或轮换 | `account_selector_unavailable` | P1（运维） |
| C9 | `custom` 工具不被 xAI 接受 | 旧版 Codex 或 apply_patch 发送 `type: custom` | xAI 400，`unknown variant custom` | P1 |
| C10 | 远端压缩不可用 | 客户端发送 `compaction_trigger` 或调用 `/responses/compact` | xAI 400 `unknown item type` / 404 `unknown_endpoint` | P1（条件） |

## 5. 问题详情

### C1 `namespace` 工具

**现象**

Codex 的 tools 列表不是纯 function 列表。探针捕获到 9 个工具：

```text
exec_command, write_stdin, request_user_input, view_image,
namespace(multi_agent_v1), get_goal, create_goal, update_goal, web_search
```

`multi_agent_v1` 内部是 4 个普通 function：

```text
close_agent, resume_agent, send_input, spawn_agent
```

**上游错误**

Codex 用户侧看到：

```text
upstream_status: HTTP 400
Failed to deserialize the JSON body into the target type:
tools[0].type: unknown variant `namespace`, expected one of
`function`, `web_search`, `x_search`, `image_generation`,
`collections_search`, `file_search`, `code_execution`,
`code_interpreter`, `mcp`, `shell`, `tool_search`
```

上游支持的类型列表说明 `namespace` 不是可协商的工具类型，必须在网关侧展开或丢弃。

**影响**

- 不处理：整个回合直接失败，Codex 无法工作。
- 直接丢弃：回合可以通过，但 Codex 永久失去多子代理能力，`spawn_agent`、`send_input` 等工具不可见。

**根因**

`GrokResponsesRequest::encode` 在 `backend/crates/providers/xai/src/transport/request/mod.rs:65` 直接克隆客户端 body，只改 `model`、`stream`、`prompt_cache_key`，没有对 Codex 专有工具做规范化。xAI 只接受它认识的工具类型，`namespace` 不在其中。

**需求行为**

- 展开 `namespace.tools`，把内部 function 提升为顶层 function 工具，保留 `name`、`description`、`parameters`。
- 如果 `tool_choice` 引用了 namespace，改写为对应的顶层工具名或退回 `auto`。
- 工具名冲突时加稳定前缀，不能静默覆盖。
- 如果某个 namespace 无法安全展开，记录一次告警并丢弃该 namespace，不能让整个请求失败。
- 只对 xAI Responses 路径生效，不改 Chat Completions 和 Anthropic 路径。

**验收**

- 含 `multi_agent_v1` 的 Codex 请求返回 200。
- Codex 能看到 `spawn_agent` 等工具；至少一次简单子代理调用可完成。
- 不含 namespace 的普通请求行为不变。

### C2 reasoning 回放

**现象**

Codex 第二轮及以后会把上一轮的 `reasoning` 项放回 `input`，其中带 `encrypted_content`。实测长度包括 396、419、570、954、1179、1324、1396、1820、2372 字节。

**上游错误**

```text
HTTP 400
Could not decode the compaction blob. Ensure it is unmodified from the compact response.
type: invalid_request_error
code: invalid-argument
```

**验证**

- 保留 reasoning：第二轮必现 400。
- 丢弃 reasoning：同一个任务立即通过，后续 3 轮工具调用也全部通过。
- Codex 的本地压缩请求同样会回放 reasoning，实测加密内容长度 664–1710 字节；所以 C2 是自动压缩遇到的第一道 400。
- 纯上游首个请求先倒在 `namespace`；只修 namespace 后，压缩请求稳定倒在 `compaction blob`。

**根因**

- `GrokResponsesRequest::encode` 原样透传 `input`，包括 `reasoning.encrypted_content`。
- 网关已经能识别这类错误：`backend/crates/providers/xai/src/transport/network.rs:1529` 的 `reasoning_decode_failed` 会匹配 `Could not decode the compaction blob`。
- 但恢复逻辑只覆盖网关自己托管的 continuation：`backend/crates/providers/xai/src/provider/failure.rs:303` 的 `map_continuation_failure` 要求 `ContinuationAttempt::Native`。Codex 使用 `store: false` 加全量历史，属于客户端托管历史，不在恢复范围内，400 直接透传给 Codex。
- 账号亲和键来自 `prompt_cache_key`（`identity.rs:54`），理论上同一会话会固定账号；但当前证据只能证明“回放必失败、剥离必成功”，还不能区分是 xAI 加密内容绑定原生 continuation，还是账号切换导致无法解密。实现阶段需要加账号 ID 日志确认。

**需求行为**

- 对 xAI 的客户端托管历史请求，发送前移除 `input` 中的 `reasoning` 项，或至少移除其中的 `encrypted_content`。
- 如果选择“先保留、失败再重试”，只允许重试一次：收到 `reasoning_decode_failed` 后剥离 reasoning 重发，标记为 replay-safe，避免重复计费和死循环。
- 网关自己托管的 native continuation 行为保持不变，仍按现有 `HistoryUnavailable` / `ClientReplayRequired` 处理。
- 不修改非 xAI provider 的 reasoning 处理。

**验收**

- 连续 20 轮、每轮至少一次工具调用的 Codex 会话无 400。
- 重试路径最多触发一次，账单和账号状态不重复累计。
- 原生 `previous_response_id` 会话回归通过。

### C3 空 tools 仍带 `tool_choice`

**现象**

Codex 在自动压缩/摘要阶段会发一个特殊请求：

```text
tool_types=[]
tool_choice="auto"
tools_count=0
parallel_tool_calls 仍在 body 中
```

**上游错误**

```text
HTTP 400
Invalid request content: A tool_choice was set on the request but no tools were specified.
type: invalid_request_error
code: invalid-argument
```

**验证**

- shim 在 tools 为空时删除 `tool_choice` 和 `parallel_tool_calls` 后，同一个低上下文任务完成，压缩摘要请求被上游正常处理，随后 Codex 继续正常工具轮次。
- 这也是 Codex 自动压缩的请求形态：`x-codex-turn-metadata` 中 `request_kind=compaction`，最后一条 input 是固定摘要提示。
- 当 reasoning 和空 tools + `tool_choice` 同时存在时，xAI 先返回 reasoning 解密错误；只剥离 reasoning 后，压缩请求稳定复现本条 400。

**根因**

`GrokResponsesRequest::encode` 只做模型和会话字段绑定，不检查 tools 与 tool_choice 的一致性。

**需求行为**

- 当 `tools` 缺失或为空数组时，删除 `tool_choice` 和 `parallel_tool_calls`。
- 对 `request_kind=compaction` 的压缩请求同样生效，不能因为它是特殊请求而跳过。
- 只做字段清理，不伪造工具，不改变正常请求。
- 记录 debug 日志，便于确认压缩路径是否被触发。

**验收**

- `model_context_window = 8000`、`model_auto_compact_token_limit = 5000` 的任务完成。
- 日志中能看到空 tools 的压缩请求，且上游返回 200。
- 单独构造不含 reasoning 的空 tools + `tool_choice` 请求不再返回 400。

### C4 自动压缩（本地摘要）

**Codex 的压缩路径**

- 本地摘要：所有非 OpenAI/Azure provider 使用。客户端发正常 `/responses` 请求，最后追加一条摘要提示，模型返回明文摘要；客户端把摘要作为下一条 user message 注入新窗口。
- 远端压缩 v2：仅 OpenAI/Azure provider 使用。请求末尾追加 `{"type":"compaction_trigger"}`，服务端返回一个 `compaction` item（encrypted_content），客户端后续回放该 item。
- 远端压缩 v1：`POST /responses/compact`，同样返回 compaction item。

当前 Codex 配置是 `model_provider = "custom"` + `grok-4.7`，因此走本地摘要。远端路径见 C10。

**本地压缩实测**

触发条件：`model_context_window = 8000`、`model_auto_compact_token_limit = 5000`。

压缩请求形态：

```text
path=/v1/responses
tools_count=0
tool_choice="auto"
parallel_tool_calls=true
store=false
previous_response_id=null
include=["reasoning.encrypted_content"]
reasoning={"effort":"high"}
client_metadata.x-codex-turn-metadata.request_kind="compaction"
input_types=[message,message,message,message,reasoning,function_call,message,function_call_output,message]
last_input="You are performing a CONTEXT CHECKPOINT COMPACTION. Create a handoff summary..."
```

响应是普通 assistant 文本；Codex 把它作为 summary 注入下一个窗口。随后 `request_kind` 变回 `turn`，`window_number` 递增，`context_window_id` 变化。

一次任务中连续触发 4 个窗口；全部修复后任务完成，口令 `BANANA-42` 和 50/100/150 行结果都保留。

**失败链（逐层隔离）**

| 已修复范围 | 压缩请求结果 |
| --- | --- |
| 纯上游 | 首个请求 400 `unknown variant namespace`，到不了压缩 |
| 只修 namespace | 压缩请求 400 `Could not decode the compaction blob`（C2） |
| 修 namespace + reasoning | 压缩请求 400 `A tool_choice was set...`（C3） |
| 修 namespace + reasoning + 空 tools | 压缩请求 200，连续 4 个窗口完成 |

xAI 的校验顺序是 reasoning 解密错误先于空 tools 的 `tool_choice` 错误。因此真实压缩先暴露 C2，再暴露 C3；单独构造不含 reasoning 的空 tools + `tool_choice` 请求可以稳定复现 C3。

**根因**

- 压缩请求也是客户端托管请求（`store=false`、`previous_response_id=null`），C2 的 reasoning 剥离和 C3 的空 tools 清理必须对它同样生效。
- 当前 `GrokResponsesRequest::encode` 没有按 `request_kind` 或请求形态做任何区分，压缩请求和普通 turn 一样原样透传。
- `x-codex-turn-metadata` 已经把压缩标记为 `request_kind=compaction`，网关可以直接用于观测和验收，但清洗不能只依赖这个字段。

**需求行为**

- 对所有 xAI 客户端托管请求执行 C2/C3 清洗，包括 `request_kind=compaction`；不能跳过压缩请求。
- 压缩请求不带工具是正常形态，不能因为 `tools=[]` 拒绝；删除 `tool_choice`/`parallel_tool_calls` 后继续。
- 保留 `request_kind=compaction` 作为日志和指标维度，统计压缩次数、窗口数、耗时和成功率；不要用它改变鉴权或计费。
- 本地摘要返回明文即可，不要求 xAI 产生 compaction item。

**验收**

- 强制 4 个窗口的任务完成，早期口令和三次工具结果都保留。
- 每次压缩请求上游 200，无 `compaction blob` 或 `tool_choice` 400。
- 压缩次数、窗口数和耗时可在日志或指标中看到。

### C5 `web_search` 工具

**现象**

Codex 的 tools 中包含 `{"type": "web_search"}`。网关原样转发后请求没有报错，但模型在推理中明确表示“当前环境没有 web_search 工具”，随后改用 curl 访问公开天气 API 完成任务。

补充探针：直接向网关发送只带 `{"type":"web_search"}` 的请求，xAI 返回的 `response.created` 事件里 `tools` 已经是空数组，流里没有 `web_search_call`，模型只回复了一句“I'll look up the current weather in Tokyo.”就结束。说明 Build 端点接受这个类型名，但不会执行，也不会把工具暴露给模型。

**影响**

Codex 的联网搜索能力不可用，但不会导致回合失败，属于静默降级。

**根因**

xAI Grok Build 对 `web_search` 这种内置工具在 OAuth Build 账号下不执行。网关没有做能力探测，也没有把“不支持”反馈给 Codex。

**需求行为**

- 确认 xAI Build 是否在所有账号档位都忽略 `web_search`。如果确认不支持，在发送前移除该工具，并在网关日志和文档中明确标注。
- 如果某些档位支持，按档位保留并返回来源；不能继续让模型看不见却以为工具存在。
- 如果移除，Codex 仍可用 shell/curl 兜底，但文档要写清楚。

**验收**

- 搜索任务要么返回带来源的结果，要么返回明确的“不支持 web_search”信号。
- 不出现“请求成功但模型说没有工具”的静默状态。

### C6 `grok-4.6` 模型

**现象**

- 直接请求网关或经 new-api 请求 `grok-4.6` 返回 404：`Model unavailable for this API key. Check the model name.`
- xAI 官方 `/v1/models` 当前只列 `grok-4.7`。
- 但 xAI `/v1/responses` 仍可正常服务 `grok-4.6`，已用客户端版本 `1.0.13` 验证 200。
- 网关默认 `model_catalog_is_exhaustive = true`，目录里没有 4.6 就直接拒绝，不会交给上游验证。

**影响**

new-api 渠道即使配置了 `grok-4.6`，请求也在网关层被 404，Codex 和 Claude Code 都无法使用 4.6。

**需求行为**

- xAI provider 的模型目录改为非穷尽，允许目录外的模型名透传给上游验证；或为 `grok-4.6` 增加显式路由。
- `/v1/models` 同时列出 `grok-4.6` 和 `grok-4.7`。
- new-api 渠道模型填 `grok-4.6,grok-4.7`，映射保持同名。
- 4.6 不可用时返回上游的真实错误，不要用目录门禁伪装成 404。

**验收**

- `grok-4.6` 直连网关 200。
- `grok-4.6` 经 new-api 200。
- `grok-4.7` 行为不变。

### C7 Codex 模型元数据

**现象**

未配置 `model_catalog_json` 时，Codex 警告：

```text
Model metadata for grok-4.7 not found
```

配置 CC Switch 的 `cc-switch-model-catalog.json` 后警告消失，任务正常。该文件包含 `grok-4.6`、`grok-4.7` 及推理档位。

**定性**

这不是网关协议错误，是 Codex 客户端缺少模型元数据。可以接受“文档要求配置 catalog”，也可以由网关提供兼容的模型元数据接口，但不能让用户以为网关坏了。

**需求行为**

- 在部署文档和 Codex 接入示例中给出 `model_catalog_json` 的配置方法。
- 如果网关后续提供 Codex 兼容的 `/models` 元数据，必须包含上下文窗口、推理档位和模型显示名。

**验收**

- 按文档配置后 Codex 不再警告，模型选择器显示 4.6/4.7。

### C8 new-api 503 与账号运维

**现象**

new-api 新建渠道测试返回 503，网关日志为 `account_selector_unavailable`。

**根因**

旧的 100 个账号与 grok2api 共用同一批 OAuth 凭据。网关刷新会轮换 refresh token，grok2api 侧旧副本失效，网关侧账号也随之不可用。重新从 grok2api 导出 100 个新账号、直接导入并重新绑定代理后恢复。

**需求行为**

- 运维文档明确：不要长期共用会轮换的 refresh token；需要时重新导出并导入。
- 渠道健康检查要能区分“账号选择器无可用账号”和“new-api 配置错误”。
- 监控账号 normal 数量、代理绑定数量和最近刷新失败数。

**验收**

- 新账号导入后 100 个 normal，代理绑定 100。
- new-api 渠道测试 200，连续请求无 503。
- 出现 503 时，日志能直接指向账号选择器而不是模型或网络。

### C9 `custom` 工具（apply_patch）

**现象**

合成请求发送：

```json
{"type":"custom","name":"apply_patch","description":"Apply a patch","format":{"type":"grammar","syntax":"lark","definition":"start: /.+/"}}
```

xAI 返回：

```text
Failed to deserialize the JSON body into the target type:
tools[0].type: unknown variant `custom`, expected one of
`function`, `web_search`, `x_search`, `image_generation`,
`collections_search`, `file_search`, `code_execution`,
`code_interpreter`, `mcp`, `shell`, `tool_search`
```

**影响**

Codex CLI 0.174.0 的 tools 列表里没有 custom，实际用 `exec_command` 改文件，所以本次任务没有触发。但 Codex 的 apply_patch 在多个版本里以 `custom` 工具发送；这些版本会整个回合失败。

**根因**

- xAI Responses 的 `GrokResponsesRequest::encode` 原样透传 tools。
- `backend/crates/providers/xai/src/transport/request/chat.rs:18` 的 Chat 路径已经把 `custom` 降级为 `function`，并把 `custom_tool_call` / `custom_tool_call_output` 转成 `function_call` / `function_call_output`；Responses 路径没有复用这段逻辑。

**需求行为**

- 在 xAI Responses 路径复用 Chat 路径的 custom 降级：`custom` 工具转 `function`，参数用字符串 `input` 包装；`tool_choice` 里的 `custom` 改 `function`。
- `custom_tool_call` 输入转 `function_call`，`custom_tool_call_output` 转 `function_call_output`。
- 保留工具名和描述，不改变 Codex 侧的工具名。

**验收**

- 合成 custom 工具请求返回 200。
- 用支持 apply_patch 的 Codex 版本跑一次改文件任务成功。

### C10 远端压缩

**实测**

- `input` 追加 `{"type":"compaction_trigger"}`：xAI 400 `unknown item type "compaction_trigger"`，并列出允许的 input item 类型：`message`、`reasoning`、`function_call`、`function_call_output`、`shell_call`、`shell_call_output`、`web_search_call`、`file_search_call`、`code_interpreter_call`、`mcp_call`、`custom_tool_call`、`image_generation_call`、`compaction`。
- 发送 `{"type":"compaction","encrypted_content":"..."}`：xAI 400 `Could not decrypt the provided encrypted_content`；只有 xAI 自己签发的 blob 才能解密，而 xAI 不接受 trigger，也不会签发。
- `POST /v1/responses/compact`：404 `unknown_endpoint`。

**结论**

- xAI 不支持 Codex 远端压缩 v2 或 v1。
- Codex 只在 provider 是 OpenAI/Azure 时选择远端路径；当前 custom provider 不会走远端，所以本地压缩是主路径。
- 如果用户把 provider 改成 openai 指向网关，Codex 会发 `compaction_trigger`，必然失败。

**需求行为**

- 文档明确：Codex 接 codex-proxy 时必须使用 custom provider（或至少非 OpenAI provider），让 Codex 走本地摘要。
- 网关检测到 `compaction_trigger` 时返回明确的 `compaction_not_supported` 4xx，不要透传 xAI 的 `unknown item type`。
- 如果未来要支持远端压缩，需要网关自己实现 compaction item 的签发、加密、存储和解密，属于独立项目，不在本次范围。

**验收**

- 合成 `compaction_trigger` 请求返回明确错误码，不出现 xAI 原始反序列化错误。
- 文档示例使用 custom provider，Codex 实际走本地压缩。

## 6. 方案对比

### 方案 A：网关请求规范化（推荐）

在 xAI Responses 的 `GrokResponsesRequest::encode` 或 `to_json_bytes` 增加 wire 清洗层：

- 展开 `namespace`，把 `custom` 降级为 `function`，剥离 `reasoning.encrypted_content`。
- `tools` 为空时删除 `tool_choice` 和 `parallel_tool_calls`。
- 检测 `compaction_trigger`，返回明确的“不支持远端压缩”错误。
- 只改 xAI Responses 路径，不动 Chat Completions 和 Anthropic 路径。

优点：所有 Codex 客户端共享；改动集中、可测试、可上游合并；本地压缩的明文摘要已实测可行。

缺点：需要改网关源码、重新构建镜像并回归 new-api/Claude Code。

### 方案 B：客户端 shim / Codex 分支

让每个 Codex 用户在本机跑 shim，或维护一个 Codex 分支。

优点：网关零改动，验证最快。

缺点：不可分发，覆盖不到 new-api 和其他客户端；shim 还要自己处理 SSE；不适合作为产品方案。

### 方案 C：网关实现远端压缩

网关自己签发、加密、存储和解密 compaction item，或把 `compaction_trigger` 翻译成摘要。

优点：理论上能保留 Codex 远端压缩的上下文效率。

缺点：需要 blob 签发、加密、存储、解密和跨账号策略；xAI 不接受 `compaction_trigger`，等于在网关里重建一套 OpenAI 压缩服务；范围和风险远超当前需求。

推荐方案 A。方案 B 只用于本次探究；方案 C 只在未来明确需要远端压缩时单独立项。

## 7. 需求清单

| 需求 | 内容 | 优先级 | 对应问题 | 验收 |
| --- | --- | --- | --- | --- |
| R1 | 展开 namespace 工具 | P0 | C1 | AT4 |
| R2 | 处理 reasoning 回放 | P0 | C2 | AT3 |
| R3 | 空 tools 清理 tool_choice | P0 | C3 | AT2 |
| R4 | 本地压缩清洗与验证 | P0 | C4 | AT5 |
| R5 | web_search 能力对齐 | P1 | C5 | AT6 |
| R6 | grok-4.6 路由与目录 | P1 | C6 | AT7 |
| R7 | Codex 模型元数据文档 | P2 | C7 | AT8 |
| R8 | 账号与 new-api 运维 | P1 | C8 | AT9 |
| R9 | custom 工具降级为 function | P1 | C9 | AT11 |
| R10 | 远端压缩策略与明确错误 | P1 | C10 | AT12 |

## 8. 非目标与约束

- 本阶段不改已部署应用代码；先评审本规格，再决定实现方式和发布节奏。
- 不实现远端压缩 item 的签发、加密、存储和解密；xAI 不支持 `compaction_trigger`，本次只保证本地摘要路径。
- 不修改 Codex 客户端；通过文档约束 provider 选择和本地压缩路径。
- 修改必须保持上游可合并：优先放在 xAI provider 的请求规范化层，不引入 fork 专属的大改。
- 不改变 Chat Completions 和 Anthropic 协议路径，Claude Code 经 new-api 的行为必须回归通过。
- 不伪造模型能力，不吞掉上游错误；无法支持的工具要显式记录并反馈。
- 重试必须有上限，标记 replay-safe，避免重复计费和账号状态污染。
- 日志不得输出完整 prompt、token、cookie 或账号凭据；只记录字段名、计数和摘要。
- 所有新增分支要有单元测试，覆盖正常请求、namespace、custom、reasoning、空 tools 和 compaction 六种形态。
- 测试放在 `tests/codex-compat/`，按仓库 vibe coding 规则不入库；本次只提交规格文档。

## 9. 验收测试矩阵

| 编号 | 场景 | 步骤 | 期望 |
| --- | --- | --- | --- |
| AT1 | 基础多轮工具调用 | Codex 直连网关，创建并运行 `hello.py` | 回合完成，工具执行成功 |
| AT2 | 自动压缩基础 | 上下文 8000，自动压缩 5000，跑读文件任务 | 至少 2 个窗口，压缩请求上游 200，任务完成 |
| AT3 | reasoning 回放 | 连续 20 轮，每轮至少一次工具调用 | 无 `compaction blob` 400，最多一次重试 |
| AT4 | namespace / 子代理 | Codex 请求含 `multi_agent_v1`，调用 `spawn_agent` | 请求 200，子代理可创建或明确降级 |
| AT5 | 本地压缩 + 记忆保留 | 连续 4 个窗口，早期给出口令，三次工具调用后要求复述 | 4 次压缩均 200，口令和工具结果全部保留 |
| AT6 | web_search | 要求 Codex 查询实时信息 | 返回来源，或明确提示不支持 |
| AT7 | grok-4.6 | 直连网关和 new-api 各请求一次 | 均为 200，4.7 不受影响 |
| AT8 | 模型元数据 | 按文档配置 `model_catalog_json` | Codex 无元数据警告 |
| AT9 | new-api 账号健康 | 渠道测试加连续请求 | 无 503，账号 normal 数量与绑定数一致 |
| AT10 | Claude Code 回归 | 现有 Claude Code 会话调用 4.7 | 行为与改造前一致 |
| AT11 | custom 工具 | 合成 custom 工具请求，或用支持 apply_patch 的 Codex 跑改文件任务 | 请求 200，改文件成功 |
| AT12 | 远端压缩 | 合成 `compaction_trigger`，请求 `/responses/compact` | 返回明确不支持错误，不透传 xAI 反序列化错误 |

## 10. 证据附录

### 10.1 请求形态

命名空间探针：

```text
tool_types=["function","function","function","function","namespace","function","function","function","web_search"]
tool type=function name=exec_command
tool type=function name=write_stdin
tool type=function name=request_user_input
tool type=function name=view_image
namespace name=multi_agent_v1
  inner=close_agent,resume_agent,send_input,spawn_agent
tool type=function name=get_goal
tool type=function name=create_goal
tool type=function name=update_goal
tool type=web_search
```

多轮工具调用：

```text
input_types=["message","message","message","message","reasoning","function_call","message","function_call_output"]
drop_reasoning keys=["content","encrypted_content","id","summary","type"] encrypted_len=1396
```

压缩请求（`request_kind=compaction`）：

```text
path=/v1/responses
tools_count=0
tool_choice="auto"
parallel_tool_calls=true
store=false
previous_response_id=null
include=["reasoning.encrypted_content"]
reasoning={"effort":"high"}
x-codex-turn-metadata.request_kind="compaction"
input_types=["message","message","message","message","reasoning","function_call","message","function_call_output","message"]
last_input="You are performing a CONTEXT CHECKPOINT COMPACTION. Create a handoff summary..."
reasoning.encrypted_content len=664..1710
```

压缩后的下一个请求 `request_kind=turn`，`window_number` 递增，最后一条 input 是明文摘要：

```text
Another language model started to solve this problem and produced a summary...
# 上下文交接摘要
```

### 10.2 上游错误原文

```text
Could not decode the compaction blob. Ensure it is unmodified from the compact response.
```

```text
Invalid request content: A tool_choice was set on the request but no tools were specified.
```

```text
Model unavailable for this API key. Check the model name.
```

```text
Failed to deserialize the JSON body into the target type:
tools[0].type: unknown variant `custom`, expected one of
`function`, `web_search`, `x_search`, `image_generation`,
`collections_search`, `file_search`, `code_execution`,
`code_interpreter`, `mcp`, `shell`, `tool_search`
```

web_search 原始探针：请求带 `{"type":"web_search"}`，xAI 的 `response.created` 事件中 `tools` 为空数组，流里没有 `web_search_call`，模型只输出一句“I'll look up the current weather in Tokyo.”。

远端压缩错误：

```text
input[1]: unknown item type "compaction_trigger"; expected one of:
message, reasoning, function_call, function_call_output, shell_call,
shell_call_output, web_search_call, file_search_call, code_interpreter_call,
mcp_call, custom_tool_call, image_generation_call, compaction
```

```text
Could not decrypt the provided encrypted_content.
Ensure the value is the unmodified encrypted_content from a previous response.
```

```text
404 unknown_endpoint
The requested API endpoint does not exist.
```

### 10.3 代码位置

- `backend/crates/providers/xai/src/transport/request/mod.rs:65`：xAI Responses 请求直接克隆客户端 body。
- `backend/crates/providers/xai/src/transport/request/mod.rs:90`：`to_json_bytes` 原样序列化，没有工具或 reasoning 清洗。
- `backend/crates/providers/xai/src/provider/failure.rs:303`：`map_continuation_failure` 只在 `ContinuationAttempt::Native` 时恢复 reasoning 解码失败。
- `backend/crates/providers/xai/src/transport/network.rs:1529`：`reasoning_decode_failed` 已能识别 compaction blob 错误。
- `backend/crates/providers/xai/src/transport/request/identity.rs:54`：会话种子来自 `prompt_cache_key` 或 `x-grok-session-id`，用于派生账号亲和键。
- `backend/crates/providers/xai/src/transport/request/chat.rs:18`：Chat 路径已有 custom 工具降级和 `custom_tool_call` 转换，Responses 路径尚未复用。
- `backend/crates/gateway-api/src/data_plane/codex/request.rs:86`：网关已解析 `x-codex-turn-metadata` 的 `request_kind`，可用于压缩指标。
- `backend/crates/gateway-api/tests/data_plane/responses/http.rs:732`：测试确认 xAI 路径会把 `compaction_trigger` 留给 provider adapter，但 adapter 目前原样转发。

### 10.4 任务结果

| 任务 | 处理 | 结果 |
| --- | --- | --- |
| `hello.py` | 剥离 namespace、reasoning | 成功，exit code 0 |
| `math_utils.py` | 剥离 namespace、reasoning | 成功，3 轮工具调用 |
| 4 窗口压缩 | 剥离 namespace/reasoning + 空 tools 清理 | 成功，`BANANA-42` 与 50/100/150 保留 |
| 分层隔离 | 只修 namespace / 再修 reasoning / 再修空 tools | 分别复现 namespace、compaction blob、tool_choice 三种 400 |
| 远端压缩探针 | `compaction_trigger` / `compaction` item / `/responses/compact` | 400 / 400 / 404 |
| 东京天气 | 保留 web_search | 成功但降级为 curl，模型称无 web_search |

## 11. 开放问题

1. xAI 的 `encrypted_content` 是绑定账号、绑定原生 response，还是绑定压缩会话？需要在实现阶段记录每次请求的账号 ID 和 response ID 才能定论。
2. xAI Grok Build 是否支持展开后的 `spawn_agent` 等 function 工具？需要一次真实子代理调用验证。
3. xAI Build 是否支持 Responses 的 `web_search`？如果不支持，是移除还是映射到 Live Search，需要产品决策。
4. `grok-4.6` 是长期可用还是过渡模型？如果官方随时下线，需要降级提示和模型列表动态刷新。
5. new-api 是否会对 tools 或 input 做二次转换？当前表现是透传，但建议在实现后用请求抓包确认。
6. Codex 是否会在某些版本或 provider 配置下，对 custom provider 也选择远端压缩 v2？需要在网关侧统计 `request_kind=compaction` 和 `compaction_trigger` 的出现情况。
7. xAI 是否会支持 `compaction_trigger` 并签发 compaction item？如果支持，R10 可以从“明确拒绝”升级为透传。
8. 本地压缩摘要的质量和长度是否稳定？需要在长会话中统计摘要 token 数、关键信息保留率和二次压缩成功率。

## 12. 建议实施顺序

1. R1 + R2 + R3 同批完成：namespace、reasoning、空 tools 是自动压缩的最小闭环，缺一项都过不了 4 窗口验收。
2. R4 本地压缩验收与指标：统计 `request_kind=compaction` 的次数、窗口数、耗时和成功率。
3. R9 custom 工具降级：覆盖 apply_patch 版本。
4. R6 grok-4.6 路由：恢复 4.6 可用性。
5. R5 web_search、R10 远端压缩策略：按上游能力验证结果落地。
6. R7 文档、R8 运维：与代码改动分开交付。
