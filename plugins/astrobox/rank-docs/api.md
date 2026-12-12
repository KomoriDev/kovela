# kovela-rank v1

插件默认地址 `https://kovela.komoridevs.icu/api/kovela-rank/v1`。以下路径相对此地址。使用 JSON 和 Unix 毫秒时间戳，错误返回 `{error:{code,message}}`。匿名可读榜，带 `Authorization: Bearer <token>` 时同时返回本人名次。榜单写入和个人数据均需要会话。请求体上限 16 KiB。

## 上线与联调

从仓库根目录运行 `pnpm --filter @kovela/worker db:local` 后用 `pnpm dev:worker` 联调。插件设置里的 `local` 是手机本地模式，不是本地 Worker。生产环境按主仓库部署流程先迁移 D1，再部署 Worker。用 `GET /games` 确认返回三个游戏后，再在 AstroBox 开启上传。每台设备都需要实际验证一次从激活或换肤切回榜单的互联注册。

## 接口

| 请求 | 说明 |
| --- | --- |
| `GET /games` | `{games:[...]}`。可用 `packages` 传逗号分隔的包名，最多 50 个。 |
| `GET /games/{game}` | 游戏名、包名、榜单配置与分数范围。 |
| `POST /sessions` | `{profile:{source,id,name,avatarJpeg?},ownerKey}`，201 返回 `{token,expiresAt,player,trust:"claimed"}`。一次只保留一个有效会话，30 天过期。 |
| `GET /avatars/{hash}.jpg` | 公开玩家的 JPEG 缩略图，哈希为完整 SHA-256。无图或已隐藏返回 404。 |
| `POST /games/{game}/scores:batch` | `{scores:[{clientId,board,value,achievedAt,deviceModel?}]}`，每次 1 至 20 条。`results` 逐条返回 `accepted`（带型号时返回该型号总榜的 `best`、`rank`）、`duplicate` 或 `rejected`（含 `reason`）。 |
| `GET /games/{game}/boards/{board}/entries` | `period=all/week/day`，`limit=1..100`，支持 `cursor` 和登录时的 `around=true`。`deviceModel` 为空或缺省时查询全部设备。返回 `{board,period,deviceModel,total,entries,me,nextCursor}`，`includeModels=1` 时附加当前游戏该榜所有公开总榜型号 `deviceModels`，不受分页和周期影响。 |
| `GET /players/me`、`PATCH /players/me` | 查询自己或传 `{hidden:true/false}` 隐藏、恢复榜单展示。隐藏时仍保存成绩。 |
| `DELETE /players/me` | 删除玩家、成绩、回执、进度，会话失效。成功返回 204。 |
| `GET /games/{game}/progress/me`、`PUT /games/{game}/progress/me` | 可选进度，读取 `{rev,data,updatedAt}`，首次版本 0。写入 `{baseRev,data,updatedAt}`，对象上限 2 KiB，冲突返回 409 和当前版本。首批三个游戏未启用。 |

## 型号范围

`deviceModel` 为系统型号字符串，最多 64 字符，合并多余空格，ASCII 大小写不区分。型号字段非法的提交返回 `INVALID_DEVICE_MODEL`；缺省或通用占位符只进全榜。`entries[].deviceModel` 是获得该成绩的型号，旧成绩为空串。更换游戏或型号时重置分页。型号由客户端上报，不是设备所有权证明。

## 身份和存储

- AstroBox 提供的资料不是账号所有权证明。插件首次连接时在本机保存独立的 32 字节随机值，按服务地址、账号来源和账号 ID 派生 `ownerKey`。不要记录请求体、凭据或 Authorization。换机不会自动合并同名玩家。
- 用户选择「昵称和头像」后，Kovela 从 `account.get-current` 返回的可选 HTTPS 地址获取图片，在本机裁成 96×96 JPEG（最多 10 KiB），只发送缩略图的标准 Base64，不发送头像原地址、设备安装 ID、购买记录或爱发电绑定。`avatarJpeg` 缺省时保留旧图，`null` 移除，换图覆盖。共享同一张图的其他公开玩家不受影响。
- 玩家资料提供可选 `avatar: {hash,url}`，官网、插件与分享图使用同源 JPEG，手环仍使用文字榜。隐藏和删除不能撤回他人已下载的分享图片。
- 只接受登记的整数分数。超过 30 天的离线成绩拒收；未来超过 5 分钟的时间按当前时间记录。同分按服务端首次收到的先后排序。以收到时间划分上海时间日榜和周一开始的周榜。客户端 `meta` 和 `durationMs` 不持久化。
- 同玩家、同游戏、同 `clientId` 在离线窗口内只入账一次。全设备和每个型号各最多三条最佳成绩，日周切换时复用原行；全设备和型号榜共用回执，在同一事务更新。每 15 分钟清理最多 500 条超过 31 天的回执。退出或断线不删除已排队的成绩。
- 共用 Kovela 的 Cloudflare 配额。尤其关注 D1 `rows_read`、`rows_written` 和单库大小：榜单人数和本人排名的精确计数随人数增长。实际使用量以控制台为准，参见 [D1 计费](https://developers.cloudflare.com/d1/platform/pricing/)、[D1 限制](https://developers.cloudflare.com/d1/platform/limits/)、[Workers 限制](https://developers.cloudflare.com/workers/platform/limits/)。
