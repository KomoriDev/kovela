# 手环 ↔ 插件消息协议（v1）

快应用里的 kovela-rank 库和 AstroBox 里的 Kovela 插件之间，通过互联通道交换 JSON 消息。本文档定义这些消息。

## 传输

| 方向 | 快应用侧 | 插件侧 |
|---|---|---|
| 手环 → 手机 | `connection.send({ data: <对象> })` | `on-event(interconnect-message, <字符串>)` |
| 手机 → 手环 | `connection.onmessage = (e) => e.data` | `interconnect.send-qaic-message(addr, pkg, <字符串>)` |

注意事项（都是真机上踩过的坑）：

- 快应用 `send` 的 `data` **必须是对象**，传字符串会得到 202 参数错误。固件会把对象序列化，有时还会包一层 `{"payloadText": "<JSON 字符串>"}`。插件两种形态都要接受。
- 插件发下来的是字符串，快应用里 `e.data` 可能是字符串，也可能已经被解析成对象。库两种都接受。
- 插件需要先调用 `register-interconnect-recv(addr, pkg)` 才能收到消息。宿主按「设备地址 + 包名」精确匹配，而且路由可能只认最近一次注册，所以插件在每次发送前都会重新注册一次。
- 事件里没有发送方包名，所以每条上行消息都要带上 `game` 字段。

## 消息外层

每条消息都是一个 JSON 对象，至少包含：

| 字段 | 类型 | 说明 |
|---|---|---|
| `ar` | `1` | 协议版本。没有 `ar` 字段的消息不属于 kovela-rank，双方都直接忽略，留给同一应用里的其他模块处理 |
| `id` | string | 请求 id，`[A-Za-z0-9_-]{8,40}`。回复沿用请求的 id |
| `type` | string | 消息类型 |

上行消息另有 `game`，即快应用包名，例如 `com.komoridev.watermelon`。

Kovela 2.1.0 起，`sync` 和 `board` 的消息外层支持可选 `deviceModel`，最多 64 字符。有效型号以游戏上报为准。`board` 省略型号始终表示全部型号，不能因插件识别出设备而改变范围。

Kovela 2.3 使用 V5 宿主信封的 `addr` 和 `pkgName` 定向回复，正文 `game` 必须与包名一致。缺失来源的消息不广播。带成绩的 `sync` 型号为空或为占位值、`board` 显式指定占位值时，只用发送设备的实时连接名匹配内置机型表，不发送连接名、尾码、地址。无法确定时，`sync` 仍提交到全榜；显式同型号查询返回 `MODEL_UNSUPPORTED`，不把全榜伪装成同型号榜。

`board-result` 在服务端实际筛选范围校验通过后，回显手环请求的 `deviceModel`（包括旧游戏的 `Dev Product`），以兼容旧 SDK 的回包校验和本地缓存。占位值仅作手环侧查询标记，不作服务端型号。缺省表示全部型号。

大小上限：上行单条不超过 6 KiB（插件拒收超过 8 KiB 的消息），下行单条不超过 4 KiB。

## 消息一览

| 上行（手环 → 插件） | 下行回复 |
|---|---|
| `hello` | `welcome` 或 `error` |
| `sync` | `sync-result` 或 `error` |
| `board` | `board-result`，随后可能有若干条 `avatar`，或 `error` |
| 任意请求 | 处理较慢时，先回一条或多条 `wait` |

### `hello`：查询状态

```json
{ "ar": 1, "id": "k3n9x2a1b7", "type": "hello", "game": "com.komoridev.watermelon", "sdk": "0.1.0" }
```

回复：

```json
{
  "ar": 1, "id": "k3n9x2a1b7", "type": "welcome",
  "ready": true,
  "player": { "name": "Komorebi", "avatar": "9f2c4e1a" },
  "boards": [ { "id": "classic", "name": "经典模式", "order": "desc", "format": "integer" } ]
}
```

- `ready` 为 `false` 时会附带 `code`（含义同下文的错误码），手环可以据此提示「请在 AstroBox 登录」之类。
- `player.avatar` 是头像指纹，手环用它判断本地缓存是否可用。
- `welcome` 和 `sync-result` 的 `player.badge` 是可选会员徽章档位（1、2、3、6、12、24）。不传表示未佩戴，刷新时移除原徽章。
- `boards` 是服务端登记的榜单配置。游戏没登记、或者服务端暂时不可达时，没有这个字段。

### `sync`：上传成绩与游玩进度

```json
{
  "ar": 1, "id": "p0q8w2e5r1", "type": "sync", "game": "com.komoridev.watermelon",
  "scores": [
    { "cid": "m4x1c0z9a8s7d6f5", "board": "classic", "value": 1280, "at": 1764254400000, "dur": 182000, "meta": { "fruit": 11 } }
  ],
  "progress": { "base": 3, "data": { "level": 12 }, "at": 1764254400000 }
}
```

`scores` 每项：

| 字段 | 必填 | 说明 |
|---|---|---|
| `cid` | 是 | 手环生成的成绩 id，`[A-Za-z0-9_-]{16,40}`，服务端据此去重 |
| `board` | 是 | 榜单 id，`[a-z0-9_-]{1,32}` |
| `value` | 是 | 有限数值。整数榜要求是安全整数，计时榜单位是毫秒 |
| `at` | 是 | 这局结束的时间（Unix 毫秒）。手环时钟可能不准，服务端只用它做参考 |
| `dur` | 否 | 这局用时（毫秒），供服务端做合理性检查 |
| `meta` | 否 | 附加数据，序列化后不超过 128 字节，不持久化。`restoreBest: true` 标记历史最佳，仅进入总榜 |

一批最多 8 条。`scores` 可以为空数组，用来单独同步进度。

`progress` 可以不带。字段含义：

| 字段 | 说明 |
|---|---|
| `base` | 手环上次和服务端对齐时的版本号，从未同步过为 `0` |
| `data` | 本地有未上传的修改时才带，任意 JSON 对象，序列化后不超过 2 KiB |
| `at` | `data` 最后一次修改的时间 |

只带 `base`、不带 `data`，表示只拉取服务端的最新进度。

回复：

```json
{
  "ar": 1, "id": "p0q8w2e5r1", "type": "sync-result",
  "results": [
    { "cid": "m4x1c0z9a8s7d6f5", "status": "accepted", "best": 1280, "rank": 17 }
  ],
  "progress": { "status": "saved", "rev": 4 },
  "player": { "name": "Komorebi", "avatar": "9f2c4e1a" }
}
```

`results[].status` 的取值：

| 取值 | 含义 | 手环怎么处理 |
|---|---|---|
| `accepted` | 已计入。`best` 是这个榜上的个人最好成绩，`rank` 是当前名次（可能没有） | 从队列移除 |
| `duplicate` | 这个 `cid` 之前已经上传过 | 从队列移除 |
| `rejected` | 服务端拒绝，`reason` 说明原因，例如 `OUT_OF_RANGE`、`UNKNOWN_BOARD`、`TOO_FAST` | 从队列移除，并通过 `rejected` 事件告诉游戏 |
| `retry` | 暂时没处理，例如被限流 | 留在队列，下次再传 |

`progress.status` 的取值：

| 取值 | 含义 |
|---|---|
| `saved` | 手环的 `data` 已保存，新版本号是 `rev` |
| `unchanged` | 手环没带 `data`，服务端也没有更新的版本 |
| `updated` | 服务端有更新的版本，附带 `rev`、`data`、`at`。手环没有本地修改，直接采用 |
| `conflict` | 手环带了 `data`，但 `base` 落后于服务端。附带服务端的 `rev`、`data`、`at`，由游戏决定怎么合并 |

### `board`：读取排行榜

```json
{
  "ar": 1, "id": "b7v6c5x4z3", "type": "board", "game": "com.komoridev.watermelon",
  "board": "classic", "period": "all", "limit": 10, "around": false,
  "avatars": true, "have": ["9f2c4e1a", "03bd77e0"]
}
```

| 字段 | 说明 |
|---|---|
| `period` | `all`、`week` 或 `day`，以服务端时区为准 |
| `limit` | 1～20 |
| `around` | `true` 时返回自己名次前后的条目，而不是从第一名开始 |
| `avatars` | 手环是否要头像。为 `false` 时插件不发 `avatar` 消息 |
| `have` | 手环已缓存的头像指纹，最多 64 个。插件不会重复发送这些头像 |

回复：

```json
{
  "ar": 1, "id": "b7v6c5x4z3", "type": "board-result",
  "board": "classic", "period": "all", "total": 532,
  "entries": [
    { "r": 1, "n": "西瓜大王", "s": 98120, "a": "03bd77e0" },
    { "r": 2, "n": "Komorebi", "s": 87400, "a": "9f2c4e1a", "me": 1 }
  ],
  "me": { "r": 2, "s": 87400 },
  "avatars": 1
}
```

- 条目字段尽量短，因为互联消息越小越稳：`r` 名次，`n` 昵称（最多 16 个字符），`s` 分数，`a` 头像指纹（没有头像为空字符串），`me` 表示这一条是自己。
- `entries[].b` 是可选会员徽章档位，与 `player.badge` 相同。游戏用预置的表情球小图显示，和头像传输开关无关。不传订单号、爱发电身份或徽章图片。旧版游戏可忽略此字段。
- `me` 是自己在这个榜上的名次与成绩，没上榜时没有这个字段。
- `avatars` 表示接下来还会发几张头像。

### `avatar`：头像分片（协议保留，Kovela 暂不下发头像）

```json
{ "ar": 1, "id": "b7v6c5x4z3", "type": "avatar", "h": "03bd77e0", "i": 0, "c": 2, "d": "iVBORw0KGgo..." }
```

| 字段 | 说明 |
|---|---|
| `h` | 头像指纹：缩略图字节 SHA-256 的前 8 个十六进制字符 |
| `i` / `c` | 分片序号（从 0 开始）与分片总数 |
| `d` | 这一片的 base64，不超过 2400 个字符 |

手环收齐一张头像的所有分片后，校验长度，写入 `internal://files/kovela-rank/avatars/<h>.png`。分片可能乱序到达，也可能缺失；缺失的头像不影响榜单显示，下次再请求即可。

### `wait`：请再等等

```json
{ "ar": 1, "id": "p0q8w2e5r1", "type": "wait", "reason": "AUTHORIZING" }
```

插件在等用户在手机上点授权，或在等服务端响应。手环收到后把这次请求的超时时间往后延 30 秒，最多延长到 2 分钟。

`reason` 的取值：`AUTHORIZING`（等待账号授权）、`CONNECTING`（正在连接服务端）。

### `error`：请求失败

```json
{ "ar": 1, "id": "p0q8w2e5r1", "type": "error", "code": "NOT_SIGNED_IN", "message": "请在 AstroBox 中登录账号" }
```

| `code` | 含义 |
|---|---|
| `NOT_SIGNED_IN` | AstroBox 没有登录账号 |
| `CONSENT_REQUIRED` | 用户还没在插件里同意公开昵称和成绩 |
| `PERMISSION_DENIED` | 用户拒绝了 `account.profile` 授权 |
| `UNKNOWN_GAME` | 服务端没有登记这个游戏，插件的开发者模式里也没有 |
| `UNKNOWN_BOARD` | 榜单不存在 |
| `MODEL_UNSUPPORTED` | 无法确认同型号范围，请只连接目标设备重试或切换全部型号 |
| `SERVER_UNREACHABLE` | 连不上服务端 |
| `SERVER_ERROR` | 服务端返回了意外的错误 |
| `RATE_LIMITED` | 请求太频繁 |
| `BAD_REQUEST` | 消息格式不对 |
| `BUSY` | 插件正在处理这台手环的另一个请求 |

`message` 是给用户看的中文提示，手环可以直接显示。

## 时序

```
手环（库）                          插件                                  服务端
   │ sync {scores, progress}         │                                     │
   ├────────────────────────────────►│                                     │
   │                                 │ 首次：account.get-current（弹授权）   │
   │ wait {AUTHORIZING}              │                                     │
   │◄────────────────────────────────┤                                     │
   │                                 │ POST /v1/sessions                   │
   │                                 ├────────────────────────────────────►│
   │                                 │ POST /v1/games/{g}/scores:batch     │
   │                                 ├────────────────────────────────────►│
   │                                 │ PUT  /v1/games/{g}/progress/me      │
   │                                 ├────────────────────────────────────►│
   │ sync-result                     │                                     │
   │◄────────────────────────────────┤                                     │
```

## 版本演进

- 新增字段：双方都要忽略不认识的字段。
- 不兼容的修改会把 `ar` 升到 `2`。插件对 `ar` 大于自己支持版本的消息回 `error`，`code` 为 `BAD_REQUEST`，`message` 提示更新插件。
