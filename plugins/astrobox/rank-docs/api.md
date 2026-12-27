# kovela-rank v1

插件默认地址 `https://kovela.komoridevs.icu/api/kovela-rank/v1`。以下路径相对此地址。使用 JSON 和 Unix 毫秒时间戳，错误返回 `{error:{code,message}}`。匿名可读榜，带 `Authorization: Bearer <token>` 时同时返回本人名次。榜单写入和个人数据均需要会话。请求体上限 16 KiB。

## 上线与联调

从仓库根目录运行 `pnpm --filter @kovela/worker db:local` 后用 `pnpm dev:worker` 联调。插件设置里的 `local` 是手机本地模式，不是本地 Worker。部署前迁移至 `0023_rank_memberships.sql`，其中 0013 初始化原三款游戏。用 `GET /games` 确认启用的榜单后，再在 AstroBox 开启上传。每台设备都需要实际验证一次从激活或换肤切回榜单的互联注册。

## 接口

| 请求 | 说明 |
| --- | --- |
| `GET /games` | `{games:[...]}`。可用 `packages` 传逗号分隔的包名，最多 50 个。 |
| `GET /games/{game}` | 游戏名、包名、榜单配置与分数范围。 |
| `POST /sessions` | `{profile:{source,id,name,avatarJpeg?},ownerKey,terminalId?}`，201 返回 `{token,expiresAt,player,trust:"claimed",canManage,hidden}`。同一账号的终端会话独立，30 天过期。 |
| `POST /players/me/verify-key` | 需会话；`{source,id,ownerKey}` 校验当前玩家的备份，匹配返回 204，不匹配 403。校验不提升当前会话权限，恢复后用已核验的凭据重新登录。 |
| `GET /avatars/{hash}.jpg` | 公开玩家的 JPEG 缩略图，哈希为完整 SHA-256。无图或已隐藏返回 404。 |
| `POST /games/{game}/scores:batch` | `{scores:[{clientId,board,value,achievedAt,deviceModel?}]}`，每次 1 至 20 条。`results` 逐条返回 `accepted`（带型号时返回该型号总榜的 `best`、`rank`）、`duplicate` 或 `rejected`（含 `reason`）。 |
| `GET /games/{game}/boards/{board}/entries` | `period=all/week/day`，`limit=1..100`，支持 `cursor` 和登录时的 `around=true`。`deviceModel` 为空或缺省时查询全部设备。返回 `{board,period,deviceModel,total,entries,me,nextCursor}`，`includeModels=1` 时附加当前游戏该榜所有公开总榜型号 `deviceModels`，不受分页和周期影响。 |
| `GET /players/me`、`PATCH /players/me` | 查询自己或传 `{hidden:true/false}` 隐藏、恢复榜单展示。隐藏时仍保存成绩。 |
| `PUT /players/me/badge` | 仅管理终端，`{orderNo}` 为已同步的爱发电会员订单号。成功返回更新的玩家资料和 `hidden`。未匹配实付会员或账号冲突时返回 409。 |
| `DELETE /players/me/badge` | 仅管理终端，摘下徽章并解除关联，返回更新的玩家资料和 `hidden`。 |
| `DELETE /players/me` | 删除玩家、成绩、回执、进度，会话失效。成功返回 204。 |
| `GET /games/{game}/progress/me`、`PUT /games/{game}/progress/me` | 可选进度，读取 `{rev,data,updatedAt}`，首次版本 0。写入 `{baseRev,data,updatedAt}`，对象上限 2 KiB，冲突返回 409 和当前版本。首批三个游戏未启用。 |

## 管理游戏目录

`/admin` 的「排行榜管理」通过以下站点根路径访问，使用 `Authorization: Bearer <ADMIN_KEY>`，不能使用玩家会话。目录保存在 D1 的 `rank_games`，每个游戏一行。插件刷新时重新获取目录并注册互联，官网按目录展示每个启用的榜单。

- `POST /api/admin/rank/games`：发送 `{}`，返回 `{games:[...]}`，含停用配置。
- `POST /api/admin/rank/games/save`：提交 `{id,name,enabled,revision,boards:[{id,name,unit,min,max,enabled}]}`，返回保存后的游戏配置。`revision` 为 0 表示新增，更新时传读取到的值。包名冲突或配置过期返回 409，应刷新后重新编辑。榜单按正整数最高分降序，自动支持三个周期。已保存的 ID 不能删除或重命名；停用不清除成绩，调整范围不追溯已有成绩。

## 历史最佳补录

`scores[].meta.restoreBest: true` 表示本机恢复的历史最佳。只参与全设备、同型号的总榜，不写日榜和周榜；同批次的新局分数仍按正常周期计算。`meta` 仅在归档前解析，不落库。应先部署支持此字段的 Worker 再发布手环端，旧服务会忽略标记。

若总榜原始型号为空，新的 `restoreBest` 回执与该账号、游戏、榜单的总榜最佳同分时，可补入上报的有效型号。不会覆盖已知型号，不改变原始时间和排序，也不补写日榜或周榜。普通同分、重放旧回执都不会补全型号。

## 型号范围

`deviceModel` 为系统型号字符串，最多 64 字符，合并多余空格，ASCII 大小写不区分。型号字段非法的提交返回 `INVALID_DEVICE_MODEL`；缺省或通用占位符只进全榜。`entries[].deviceModel` 是获得该成绩的型号，旧成绩为空串。更换游戏或型号时重置分页。型号由客户端上报，不是设备所有权证明。

## 身份和存储

- 排行身份是 `source + id` 的域分离摘要。服务端按此关联公开成绩和 `me`，不按昵称、终端或穿戴型号认人。原 `owner_hash` 只在持有旧密钥且尚未登记该账号时用于接回历史玩家，旧摘要本身不可逆。旧玩家不按昵称合并。
- `terminalId` 是插件根据 [AstroBox 安装标识](https://abox.run/docs/plugin-development/v4/host-api/identity)、服务地址和账号生成的 64 位十六进制摘要，无法取得授权时退回插件随机值。不发送原始安装标识。会话按玩家、独立密钥及终端摘要隔离，续签仅轮换本终端的令牌，删除玩家使全部终端会话失效。
- `ownerKey` 仍由本机随机种子按服务和账号派生，不从公开资料或宿主标识生成。首次注册绑定管理凭据。同步终端可看榜并提交公开成绩；只有管理终端可更新资料、管理可见性、读取/写入私人进度、提交隐藏成绩和删除玩家。备份仅含当前服务和账号的管理密钥、范围摘要、公开玩家 ID 和版本号。不要记录请求体、备份内容或 Authorization。
- **信任边界**：AstroBox 没有提供可验证登录证明。`trust: claimed` 只表示客户端声明的身份，知道账号来源与 ID 的第三方可能冒名提交公开成绩或抢先登记尚未加入的账号。不可用作购买、发奖或真实身份认证。
- 用户选择「昵称和头像」后，Kovela 从 `account.get-current` 返回的可选 HTTPS 地址获取图片，在本机裁成 96×96 JPEG（最多 10 KiB），只发送缩略图的标准 Base64，不发送头像原地址、设备安装 ID、购买记录或爱发电绑定。`avatarJpeg` 缺省时保留旧图，`null` 移除，换图覆盖。共享同一张图的其他公开玩家不受影响。
- 玩家资料提供可选 `avatar: {hash,url}` 和 `badge`。会员主动佩戴后，公开档位为 1、2、3、6、12 或 24，随累计实付会员月数变化。隐藏玩家、屏蔽昵称或头像时省略徽章。删除玩家自动解除关联；已下载的分享图和本地缓存无法撤回。
- 只有官方服务支持在插件里佩戴。订单号只用于核对已同步的会员订单，不加入排行榜资料或成绩；一个爱发电会员只能关联一个玩家，换绑请先摘下。昵称、客户端提交的档位及 AstroBox 账号声明都不能作为会员证明。升级先应用 `0023_rank_memberships.sql`。
- 只接受登记的整数分数。超过 30 天的离线成绩拒收；未来超过 5 分钟的时间按当前时间记录。同分按服务端首次收到的先后排序。以收到时间划分上海时间日榜和周一开始的周榜。客户端 `meta` 和 `durationMs` 不持久化。
- 同玩家、同游戏、同 `clientId` 在离线窗口内只入账一次。全设备和每个型号各最多三条最佳成绩，日周切换时复用原行；全设备和型号榜共用回执，在同一事务更新。每 15 分钟清理最多 500 条超过 31 天的回执。退出或断线不删除已排队的成绩。
- 共用 Kovela 的 Cloudflare 配额。尤其关注 D1 `rows_read`、`rows_written` 和单库大小：榜单人数和本人排名的精确计数随人数增长。实际使用量以控制台为准，参见 [D1 计费](https://developers.cloudflare.com/d1/platform/pricing/)、[D1 限制](https://developers.cloudflare.com/d1/platform/limits/)、[Workers 限制](https://developers.cloudflare.com/workers/platform/limits/)。
