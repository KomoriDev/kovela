# Kovela

Kovela 是为小米 Vela 穿戴设备打造的小游戏、表盘与授权服务，由三部分组成：

- **网站**：游戏与表盘展示页。每款游戏都能一键跳转 AstroBox 安装；付费内容跳转爱发电支持。
- **服务端**：Cloudflare Worker，负责核验爱发电订单、绑定设备、签发许可证、发送私信，以及 [kovela-rank 游戏排行榜](plugins/astrobox/rank-docs/api.md)。
- **AstroBox 插件**：买家在插件里用 AstroBox 账号或订单号激活，许可证经蓝牙写入手环。保存成功后，手环离线可用。

线上站点：<https://kovela.komoridevs.icu/> · 官方 QQ 群：<https://qm.qq.com/q/WRPKz0HsQQ>

## 工作原理

1. 买家在网站点「在 AstroBox 获取」，在 AstroBox 里把游戏装到手环。免费游戏到这一步就能玩。
2. 想解锁付费内容，就在爱发电支持。订单完成后，爱发电 Webhook 通知服务端，服务端记下购买，并私信订单号和激活引导。
3. 买家打开 AstroBox 的 Kovela 插件，用 AstroBox 账号（已绑定爱发电）或订单号验证，再选择手环。
4. 服务端向爱发电复核付款，把订单中的应用绑定到这台手环，用 Ed25519 私钥签发 `KV1` 许可证令牌。
5. 插件通过蓝牙把令牌写入手环。手环确认令牌属于本机后保存并回执，服务端再私信激活结果。

服务端连不上时，有离线激活兜底，见[离线激活](#离线激活)。

## 仓库结构

| 路径 | 作用 |
| --- | --- |
| `apps/web` | 网站：游戏展示（`/`、`/about`）与管理员签发（`/admin`） |
| `apps/worker` | Cloudflare Worker、D1 数据库、定时任务 |
| `packages/afdian` | 爱发电订单查询、私信发送、Webhook 验签 |
| `packages/license` | Ed25519 许可证签发、令牌解析与完整验签 |
| `packages/vela` | 手环激活状态机；只解读令牌，不校验签名 |
| `packages/client` | Worker 接口的 TypeScript 客户端（目前只有 `/admin` 使用） |
| `packages/protocol` | Worker、`packages/client` 与 `/admin` 共用的接口类型 |
| `plugins/astrobox` | AstroBox Kovela 插件（激活、排行榜，Rust → WASI） |
| `packages/kovela-rank` | 手环端排行榜库、离线队列和互联协议 |
| `scripts` | 品牌图标、手环激活代码生成、密钥生成、离线签发 |
| `assets/kovela.png` | 品牌图标源文件 |

手环应用都在本仓库之外，与本仓库同级：

| 仓库 | 说明 |
| --- | --- |
| `../angrybirds` | 愤怒的小鸟。第一章免费，激活后解锁全部 40 关 |
| `../billiard` | 口袋台球，需激活 |
| `../tank-turmoil` | 坦克动荡，需激活 |
| `../landlord` | 斗地主，按型号出售：普通版、联机版，见[型号](#型号付费档位) |
| `../minicraft` | Minicraft 腕上版，单一商品，含单机冒险和离线同图挑战；已签发的设备授权仍有效 |
| `../rodeo-stampede` | 云野飞骑，[一次性买断](https://afdian.com/item/9a33ee28060d11f2b3e0525400c8052f)，需安装匹配的 Kern 内核，激活后可离线骑行 |
| `../breakout` | 打砖块，经典、弹射两种玩法，免费 |
| `../tic-tac-toe` | 游击井字棋，推棋解谜，免费，包名 `com.komoridev.tictacgo` |
| `../projectile` | 抛，完全免费，不接入激活 |
| `../grok` | 表情球互动表盘，AstroBox 资源 ID `979887660254`，不走游戏授权 |
| `../kovela-watermelon` | 合成大西瓜换肤插件、皮肤资源、图片转换器，以及游戏用的免费通信模块 |
| `../watermelon` | 合成大西瓜游戏本体、单局最高分榜 |

## kovela-rank 排行榜

只需安装 Kovela 主插件。在 AstroBox 打开「Kovela → 排行榜」，选择「昵称和头像」或「仅昵称」。手环上完成一局后，在游戏的排行榜页点「同步成绩」，成功后自动刷新。手机不在时成绩留在本机。若刚使用独立换肤插件，请回到排行榜点刷新。旧的独立排行榜测试插件不再发布，切换前可在旧插件中删除测试成绩并停用；插件间不会自动迁移本地身份。

手环默认显示同型号榜，可切换到全部型号。不同型号分别保留最佳成绩，全榜每位玩家只出现一次。旧游戏成绩缺少型号或带 `Dev Product`、`ap` 等占位值时，Kovela 2.3 仅用实际发来消息的设备匹配标准型号，回复也只发给该设备。匹配在本地完成，不上传连接名、地址或尾码。无法识别的成绩只进全榜；若提示无法确认型号，请切换全部型号查看。

新版手环 SDK 从 `@system.device.getInfo()` 依次取 `model`、`product`、`deviceModel`，跳过占位值；最后仅用已知 `miProductId` 代号本地查表，不上传原始 ID、别名或序列号。读取失败或超过 2.2 秒重试一次，成功识别后在游戏会话内复用。

「待同步 0」仅表示没有排队的新成绩。手动点「同步成绩」仍会核对本机对应型号的云端总榜；本机最佳更高或云端缺失时，按当前账号和本机型号补录。历史最佳只计入总榜，不占用日榜、周榜名次。不需要重新游玩，请保留游戏数据。旧版未保存的台球练习分无法恢复。

Kovela 插件和官网 `/rank` 默认显示全部型号，可按游戏、周期和设备型号筛选。官网无需登录，可下载带型号范围的前五名榜单或单人成绩 PNG 分享图。头像仅在授权后上传 96×96 的 JPEG 缩略图，在排行榜设置里可更新或移除。

开启官方排行榜后，管理设备会根据 AstroBox 已绑定的爱发电账号自动识别会员，无需输入订单号或验证码。账号 ID 只发给官方服务，不对外展示。每个会员只关联一个玩家，换绑时先在原账号解除爱发电绑定并刷新排行榜。暂时无法查询绑定时保留上次关联。会员到期后下次刷新不再展示徽章，累计实付月数保留，续费同步后自动恢复。永久会员不受期限限制。

在「我的 → 会员徽章」可单独隐藏徽章，不影响排名和成绩。隐藏排名、屏蔽昵称或头像时也不展示徽章。徽章仅供展示，不授予管理权限或购买权益。

| 游戏 | 计分 | 榜单 ID |
| --- | --- | --- |
| 口袋台球 | 单人斯诺克清台，1 至 147 分 | `snooker` |
| 愤怒的小鸟 | 经典 40 关与太空 24 关总星数，1 至 192 星 | `stars` |
| 合成大西瓜 | 单局最高分 | `classic` |
| 云野飞骑 | 单局最远骑行距离，单位为米 | `distance` |

各榜均取个人最高值，手环看总榜，插件还能切周榜、日榜。排行榜不上传游戏存档。AstroBox 提供的是账号资料而非签名登录证明，成绩也来自手环，只适合娱乐排行，不用于验证购买或发奖。

### 排行榜管理

登录 `/admin` →「排行榜管理」→「新增游戏」。填写与游戏 SDK 一致的应用包名、榜单 ID、名称、单位和分数范围，保存后刷新插件和官网 `/rank`。无需修改插件、商品配置、官网源码或重新部署 Worker。没有宣传资料的游戏使用 Kovela 图标。手环端仍需接入 SDK 并在结算时记录对应榜单的成绩。

每款游戏可登记 1 至 16 个榜单，按正整数最高分降序排名。包名和已保存的榜单 ID 不可修改；需要变更计分方式时，停用旧榜并新建不同 ID 的榜单。停用会隐藏对应榜单并停止接收成绩，不删除历史记录。分数范围调整只校验后续提交，不回算旧成绩。排行榜配置与付费商品、许可证签发互相独立。

### 同一账号的多台设备

从 Kovela 2.1.0 开始，排行榜按 AstroBox 的账号来源和账号 ID 关联。同账号在多个终端开启排行榜后，切到「全部型号」即可查看跨型号的个人最高分。官网匿名看榜不会标「我」。昵称一致不代表是同一账号。

- **日常使用**：首次登记的设备保存原管理凭据。用同一账号登录其他设备，可以查看本人名次和同步公开成绩。切换账号需要重新同意上传。
- **换机配对**（两台设备均为 V5、使用官方服务）：新设备在「我的 → 获取管理权限」生成配对码，原设备在「我的 → 管理权限」输入并确认，新设备再点「已授权，刷新管理权限」。配对码 5 分钟有效，重建会话会使旧码失效。只输入自己设备上的码。已配对设备可以管理资料、隐私、云进度和删除排行榜数据，但不能授权其他设备。
- **撤销配对**：原设备在「我的 → 管理权限 → 管理凭据与备份」撤销全部配对。配对设备的管理权限和对应备份都将失效；用原始管理凭据恢复的设备不受影响。
- **原设备无法使用或准备卸载**：需事先从原设备的「管理凭据与备份」单独备份管理凭据。文件包含未加密密钥，请保存在插件目录外的私人安全位置。新设备在「我的 → 获取管理权限 → 管理凭据恢复」导入。仅凭相同账号不能恢复管理权限。

```bash
pnpm prepare:rank     # 同步四款游戏的 SDK，云野飞骑保留自己的榜单服务和页面，台球保留自己的页面
pnpm test:rank-games  # 需要相邻游戏仓库，检查生成一致性、型号切换和离线缓存
pnpm build:plugin     # V5 预览包 plugins/astrobox/dist/beta/Kovela.abp，不替换商店包
pnpm test             # 包含手环库、真实本地 D1 测试
cargo test --manifest-path plugins/astrobox/Cargo.toml
```

复用现有 `kovela` Worker 和 D1 绑定 `DB`，无需额外 KV 或 R2。先应用 D1 迁移至 `0028_skyherd_distance.sql`，再部署官网、Worker 与插件。旧游戏仍可使用文字榜；要显示徽章，需运行 `pnpm prepare:rank` 同步手环 SDK、图片与页面后重新打包游戏。云野飞骑的徽章由游戏目录下的 `npm run prepare:kovela` 同步。旧游戏若仍以占位值查询同型号榜，更新插件后可在原设备点「同步成绩」触发历史最佳补录。详见[部署与接口](plugins/astrobox/rank-docs/api.md)和[互联协议](plugins/astrobox/rank-docs/protocol.md)。

## 本地开发

需要 Node.js 22 和 pnpm 10.28.2。

```bash
pnpm install
cp apps/worker/.dev.vars.example apps/worker/.dev.vars
pnpm --filter @kovela/worker db:local   # 应用本地 D1 迁移
pnpm dev:worker                          # Worker：http://127.0.0.1:8787
pnpm dev                                 # 网站：http://127.0.0.1:5173
```

网站开发服务器把 `/api` 代理到 `8787`（可用 `KOVELA_WORKER_ORIGIN` 覆盖）。`/admin`、`/rank` 和插件联调需要 Worker。

本地开发时，`DEV_MODE=true` 且 Worker 与 `PUBLIC_ORIGIN` 均使用回环地址时，可用 `http://localhost:5173/admin` 或 `http://127.0.0.1:5173/admin`。协议和端口必须匹配 `PUBLIC_ORIGIN`。若 Vite 改用其他端口，请同步修改 `apps/worker/.dev.vars` 中的 `PUBLIC_ORIGIN` 并重启 Worker。生产环境仍严格匹配完整来源。

`.dev.vars` 至少要填以下几项：

- 爱发电创作者 ID（`AFDIAN_USER_ID`）和 API Token（`AFDIAN_TOKEN`）。
- `LICENSE_SIGNING_SEED`：从未跟踪的 `.secrets/worker-license.vars` 复制，必须与现有应用公钥匹配。

各字段的说明见 `apps/worker/.dev.vars.example`。

> **不要重新生成签名密钥。** `pnpm keys:create` 只用于全新环境，发现已有密钥时会拒绝覆盖。换掉 `LICENSE_SIGNING_SEED` 会让已签发的令牌再也通不过完整校验。

## 网站（`apps/web`）

### 页面

| 路径 | 内容 |
| --- | --- |
| `/` 总览 | 首屏、游戏与表盘目录及介绍、游戏画面、三步上手 |
| `/about` 关于 | Kovela 是什么、四条原则、激活的四个环节、常见问题 |
| `/admin` | [管理控制台](#管理控制台)、[管理员签发](#管理员签发)、[排行榜管理](#排行榜管理) |
| `/redeem` | 用赠送兑换码和手环设备码领取离线许可证 |

`main.ts` 按路径分流。`/admin` 单独加载管理员客户端和 `styles/admin.css`，`/rank` 只访问匿名排行榜接口，订单查询直接跳转爱发电订单页 <https://afdian.com/dashboard/order>。

Worker 以 SPA 模式托管 `apps/web/dist`（`not_found_handling: single-page-application`），所以直接访问 `/about` 也能打开。

### 技术与动效

- Vue 3 + vue-router。动效用 GSAP（ScrollTrigger），平滑滚动用 Lenis，二者通过 GSAP ticker 同步。
- 动效相关代码集中在 `src/motion/`：`useGsap` 把动画限定在组件内，卸载时自动清理；`reveal.ts` 提供滚动入场和底色渐变；`directives.ts` 提供磁吸按钮和聚光效果。
- 页面入场要等开场加载或换页幕布结束才播放，由 `stores/ui.ts` 协调。
- 系统开启「减少动态效果」时，动效、平滑滚动和开场加载都会关闭。
- 浅色主题。颜色、字体、间距都定义在 `src/styles/base.css` 的 CSS 变量里，整体调色只改这里。

### 内容与素材

游戏和表盘分别维护在 `src/data/games.ts` 的 `games` 与 `watchFaces` 中，分开统计。常见问题在 `src/data/faq.ts`。

- **主按钮**：`astroboxUrl(productId)` 使用游戏包名或表盘的数字资源 ID 生成 AstroBox 链接。
- **次按钮**：游戏有 `purchase` 时出现，跳转爱发电；未配置的游戏视为免费。表盘只显示 AstroBox 按钮，不推断定价。
- **素材**：游戏放在 `public/games/<id>/`，表盘放在 `public/watchfaces/<id>/`。

| 素材 | 规格 |
| --- | --- |
| `cover.webp` 或 `cover.png` | 1200×800 商店封面 |
| `logo.png` | 方形图标 |
| 截图 | 手环原始分辨率：竖屏 `frame: "port"` 用 212×520，横屏 `frame: "land"` 用 520×212 |

新增一款游戏：

1. 把素材放进 `public/games/<id>/`，在 `games.ts` 里加一项。
2. 首屏统计、游戏目录、滚动文字带、页脚和 AstroBox 内嵌页都读取同一份游戏数据。每款至少放一张截图，首张用于首屏轮播和画廊。另备 `public/astrobox/covers/<id>.webp`（720×480）和 `public/astrobox/logos/<id>.webp`（96×96），供内嵌页使用。
3. 如果需要激活，另外按[新增付费商品](#新增付费商品)更新服务端和插件。网站不读取 Worker 的商品配置，两边要分别维护。

站点图标由 `pnpm brand:build` 从 `assets/kovela.png` 生成：网站 Logo、favicon、apple-touch-icon 和插件图标。

## 服务端（`apps/worker`）

### 配置与密钥

公开配置在 `apps/worker/wrangler.jsonc`：

- `PUBLIC_ORIGIN`
- `PRODUCTS`：可激活商品目录
- `AFDIAN_USER_ID`
- `TURNSTILE_SITE_KEY`
- `DEV_MODE`

以下值只放在 Cloudflare Secrets，不进 Git：

| Secret | 说明 |
| --- | --- |
| `AFDIAN_TOKEN` | 爱发电 API Token |
| `LICENSE_SIGNING_SEED` | 许可证签名私钥 |
| `WEBHOOK_TOKEN` | 爱发电 Webhook 校验 |
| `TURNSTILE_SECRET_KEY` | Cloudflare Turnstile |
| `ADMIN_KEY` | `/admin` 专用的 32 字节随机密钥，不能与签名私钥相同 |
| `CLOUDFLARE_ACCOUNT_ID` | 可选，D1 所属账户 ID；需在 Worker 单独设置，Actions 的同名 secret 不会自动传入 |
| `CLOUDFLARE_ANALYTICS_TOKEN` | 可选，D1 监控专用令牌，仅授予该账户的 Account Analytics Read，不要复用部署令牌 |

### 部署

推送到 `main` 后，[`deploy.yml`](.github/workflows/deploy.yml) 会依次执行：类型检查、测试、生成品牌图标、构建网站、应用远程 D1 迁移、部署 Worker。仓库需要两个 Actions secret：

- `CLOUDFLARE_API_TOKEN`：需有 Workers 脚本、路由和 D1 写权限
- `CLOUDFLARE_ACCOUNT_ID`

手动部署时，先迁移、再部署：

```bash
pnpm brand:build
pnpm --filter @kovela/web build
pnpm --filter @kovela/worker db:remote
pnpm --filter @kovela/worker deploy
```

### 接口

| 接口 | 调用方 | 作用 |
| --- | --- | --- |
| `GET /api/config` | 插件、`/admin`、`license:issue` | 商品目录与服务状态 |
| `POST /api/orders/lookup` | 插件、`license:issue` | 按订单号列出应用与绑定状态 |
| `POST /api/activate` | 插件、`license:issue` | 绑定设备并签发许可证 |
| `POST /api/activation/report` | 插件 | 手环保存后的安装回执 |
| `POST /api/activation/status` | 插件 | 查询激活状态 |
| `POST /api/account/products` | 插件 | 按爱发电账号列出已购商品 |
| `POST /api/account/activate` | 插件 | 按爱发电账号签发 |
| `POST /api/watermelon/entitlement` | 合成大西瓜换肤插件 | 查询自定义图片权益 |
| `POST /api/webhooks/afdian` | 爱发电 | 订单通知 |
| `POST /api/admin/session` | `/admin` | 校验管理员密钥 |
| `POST /api/admin/licenses` | `/admin` | 管理员签发 |
| `POST /api/admin/rank/games` | `/admin` | 查询全部排行榜配置（含停用） |
| `POST /api/admin/rank/games/save` | `/admin` | 新增或更新一款游戏的排行榜配置 |
| `POST /api/admin/*` | 控制台 | 其他查询与操作均使用管理员 Bearer 密钥，不向公开页面发送密钥 |
| `GET /api/notices` | 官网 | 生效中的公告；插件通过 `GET /api/config?plugin=<版本>` 接收适用公告 |
| `GET /api/sponsors` | 官网 `/sponsors` | 会员与表盘 / 快应用两组鸣谢名单，返回脱敏昵称、站内头像链接、会员徽章档位和匿名人数 |
| `GET /api/sponsors/avatars/:key` | 官网鸣谢 | 代理爱发电头像，不公开原始地址或账号 ID |
| `GET /api/sponsors/count` | 官网总览 | 累计付款人数，与鸣谢名单口径一致，包含匿名付款者，同一账号只计一次 |
| `POST /api/redeem` | 兑换页 | 按设备领取离线授权，使用 `code` 和 `deviceId` |
| `POST /api/orders/verify` | 当前无客户端调用 | 核单；非本地请求要求 Turnstile 令牌 |

### 订单规则

- 已完成的付费订单和零元兑换订单都可以激活，但必须匹配对应应用的爱发电方案或 SKU。
- 同一订单里的每个应用只绑定第一台设备。同一设备可以重复激活、重新传输许可证；换设备会被拒绝。
- 查询订单时得到的爱发电核验结论会记进 `sessions.verified_at`。签发（`/api/activate`）在 120 秒内直接复用这个结论，超时才重新核对付款状态，这样一次激活只需请求一次爱发电。
- 插件默认连接 `https://kovela.komoridevs.icu`，开启头像后也会从账号头像地址下载图片。本地调试时，编译插件前设置 `KOVELA_ORIGIN=http://127.0.0.1:8787`。

### 定时任务

触发器在 `wrangler.jsonc`，`src/index.ts` 根据 `event.cron` 区分：

- `* * * * *`：私信与 AstroBox 转发重试、过期清理。改这条表达式时，要同步改 `OUTBOX_CRON`。
- `*/15 * * * *`：补单，见下节。

### 表情球等 AstroBox 原生授权商品

1. 按[部署](#部署)先应用 D1 迁移 `0018_astrobox.sql`，再发布网站和 Worker。爱发电 Webhook 保留原有的 Kovela 地址和 Token，不要改成 AstroBox 的地址。
2. 在 CreatorConsole 按 [AstroBox 付费资源文档](https://abox.run/docs/creator-tools/resource-management/paid-resources)为每个设备配置爱发电购买映射。表盘使用独立方案，不要加入 Worker 的 `PRODUCTS`。
3. 在 `/admin` →「爱发电」→「AstroBox 转发」填写商品名，粘贴爱发电购买链接或 32 位 `plan_id`（不是表情球的资源 ID `979887660254`）。手填 SKU 优先，否则从购买链接的 `sku` 提取；两者都没有时转发整个方案。同一方案多款 SKU 用逗号一次填全，保存同一方案会覆盖旧配置。未配置时默认不转发。
4. 正式售卖前用新订单联调：确认后台显示「已接收」，再由买家在 AstroBox 内验证能否解密安装。官方文档未承诺支持第三方中转。「已接收」只代表回调获得 HTTP 2xx 且 JSON `ec=200`，不代表买家已经激活。

Kovela 验签后向爱发电核对付款和 SKU。订单的所有 SKU 都必须符合配置，才将包含签名和买家信息的原始通知发往固定地址 `https://astrobox-api.astralsight.space/webhook/ifdian`，不转发 Kovela 请求头或 Token。只为数字商品启用，并确认允许向 AstroBox 传递订单信息。游戏方案不允许转发，表盘不签发 Kovela 许可证或发送游戏引导。

按订单号去重。待核单或发送失败时，原始通知暂存在 D1，从 1 分钟起退避重试，最长间隔 1 小时；后台可按订单号查询、手动排队重试。确认成功、核对不符、移除方案或满 7 天后清除待发正文。网络超时可能导致重复投递。只有收到原始通知才能转发，爱发电历史同步和游戏补单不会补发原生授权。

排查转发：Worker 不跟随重定向，HTTP 3xx 表示请求未获确认。网络失败、超时、无法读取 JSON 回执和 `ec` 非 200 会分别显示。旧版显示「AstroBox 请求失败或响应格式错误」且仍有「重试」按钮的订单，更新 Worker 后可直接点「重试」，下一分钟重新投递原文。不要先移除方案，否则会清除待发正文。

### Webhook 丢单与补单

爱发电文档写明「服务器异常时不保证及时推送」。丢一单不只是少一条私信：`purchases` 里没有记录，账号激活就看不到这个商品，买家只剩手里的订单号。

所以服务端每 15 分钟主动扫一遍爱发电订单列表（`query-order`，按创建时间倒序）：

- 把已付款、命中商品方案、但本地没有记录的订单补录进来。
- 补录和私信走 Webhook 同一条路径（`deliverPurchaseGuide`），所以补单和 Webhook 谁先到、重复推送都安全：`purchases` 和 `entitlements` 幂等写入，私信 `outbox` 的主键是 `guide:<订单号>`，先到先得。
- 每轮最多看最新两页，翻到一页里没有待补订单就停。单轮最多补 20 单（私信有频率限制），剩下的下一轮接着补。部署后的第一轮也会补回窗口内此前漏掉的订单。
- 未付款的订单本轮跳过，成交后由之后的扫描补上。

### 私信限制与投递诊断

爱发电会以 `ec 400001` 拒收含尖括号（`<`、`>`）或控制字符的私信。2026-11 起平台开始执行这条规则，当时的私信文案用 `>` 做引用，整批私信因此静默失败了三天。现在的处理：

- 文案改用 `·`。
- `AfdianService.sendMessage` 发送前会兜底清除尖括号和控制字符（保留换行），队列里的旧文案也能正常发出。
- 仍然失败时，错误码和爱发电原话写进 `outbox.last_error`。

补单每次运行记在 `reconcile_runs`（单行表，`id=1`）：扫描时刻、翻了几页、看到几单、补了几单、失败原因。怀疑补单没跑或私信没发时，先查 `reconcile_runs` 和 `outbox.last_error`。

### 新增付费商品

1. 在 `wrangler.jsonc` 的 `PRODUCTS` 里加商品：应用包名、名称、爱发电链接，以及方案 ID 或 SKU ID。部署 Worker 后才生效。
2. 同一应用按档位卖（一件爱发电商品、多个型号）时，再配 `editions`，见[型号](#型号付费档位)；手环应用读激活快照的 `edition` 决定解锁内容。
3. 离线激活的商品目录写在 `plugins/astrobox/src/offline.rs` 里，需同步更新，并给插件 `manifest.json` 升版本。
4. 在 `scripts/prepare-vela.mjs` 的默认目标里加上手环应用（`package.json` 的 `build:vela` 也加上），生成激活代码。
5. 有新迁移（`apps/worker/migrations`）时，先 `db:remote` 再部署。
6. 在网站 `apps/web/src/data/games.ts` 里给游戏加 `purchase`。

### 型号（付费档位）

一款应用可以在爱发电上作为**一件商品、多个型号（SKU）**出售，例如斗地主：

| 爱发电型号 | 价格 | 签发的型号 |
| --- | --- | --- |
| 普通版 | ¥3 | `standard` |
| 联机版 | ¥6 | `online` |
| 普通版升级联机版 | ¥3 | `online`（升级，需用同一爱发电账号在原设备上升级） |

`productId` 仍等于应用包名（插件用它做 interconnect 目标和 `open_app`），所以档位不是不同商品：型号写在签名许可证载荷的可选字段 `edition` 里。没有配置 `editions` 的商品一切照旧，许可证里没有这个字段。

配置写在商品上，`editions` 按档位**从低到高**排列：

```jsonc
{
  "productId": "com.komoridev.landlord",
  "productName": "斗地主",
  "purchaseUrl": "https://afdian.com/item/a9dc39f0e08511f1bddc52540025c377",
  "planIds": ["a9dc39f0e08511f1bddc52540025c377"],
  "skuIds": [],
  "editions": [
    { "id": "standard", "name": "普通版", "skuIds": [], "skuNames": ["普通版"] },
    { "id": "online", "name": "联机版", "skuIds": [], "skuNames": ["联机版"],
      "upgradeSkuIds": [], "upgradeSkuNames": ["普通版升级联机版"] }
  ]
}
```

- **校验**：`id` 符合 `/^[a-z][a-z0-9-]{0,31}$/` 且不重复；`name` 非空、不超过 20 字（「商品名（型号名）」总长不超过 80 字）；四个 SKU 数组都可省略，ID 与方案 ID 同规则，名称非空、不超过 40 字；每个型号至少有一个 SKU；第一个型号不能有升级 SKU。不合规时整个商品目录报 `NOT_CONFIGURED`。
- **SKU 匹配**：订单 `sku_detail` 里数量大于 0 的条目，`sku_id` 在 `skuIds` 里，或 `name`（去首尾空白）与 `skuNames` 中某项全等，即命中。按名称匹配是因为创作者不能购买自己的商品，拿不到 `sku_id`。**在爱发电上改型号名称会让名称匹配失效**，从真实订单里拿到 `sku_id` 后填进 `skuIds` / `upgradeSkuIds` 更稳。
- **订单型号**：配了 `editions` 的商品，订单必须命中某个型号的 SKU 才算买了它。型号取命中的最高档位；最高档位只经由升级 SKU 命中时是升级授权（同一单里还买了更低档位的普通 SKU 时，基础就在这单里，按普通授权处理）。
- **Webhook 兜底**：推送签名不覆盖 `sku_detail`，所以型号商品和 SKU 商品一样，`query-order` 查到订单后才落库。
- **展示名**：`entitlements.product_name`、订单查询、账号商品列表、签发结果和私信里的商品名都带型号，如「斗地主（联机版）」。升级订单的购买私信会提示「请在已激活普通版的同一台手环上激活」。
- **存储**：迁移 `0007_editions.sql` 给 `entitlements` 加了 `edition`（可空）和 `upgrade`（0/1）。只在还没签发时随订单刷新：已签发的令牌里写死了型号。

签发规则（订单号激活、账号激活、管理员签发、`license:issue` 都走同一条路径）：

- **判定范围**：只比较同一应用、同一设备码、同一买家（订单中的爱发电用户 ID，不区分大小写）的授权。不同买家即使设备码相同，也不能借用对方的普通版升级，或因对方已有联机版而被拦截。兑换码使用单独的 `gift` 身份。此规则不改变原订单的设备绑定，仍无法区分同一买家名下同码的多台手环。
- **升级**：首次绑定升级授权时，该买家必须已在本机绑定同一应用更低型号的授权，且那份授权的订单已付款（或是创作者记录）。否则返回 409 `UPGRADE_REQUIRES_BASE`。检查在占用激活凭证之前，买家先激活普通版后，可以直接重试升级。
- **防降级**：该买家已在本机持有更高型号时，不再签发或重发低档许可证，避免覆盖联机版。已有联机版时再用另一份升级订单也返回 409 `EDITION_DOWNGRADE`。其余情况下同一授权对同一设备重发照常返回原许可证。
- **账号激活**：候选订单先在 D1 里排除绑定了其他设备的，按型号从高到低、已绑定本机的优先排序，再预先跳过会被上面两条拒绝的；最多向爱发电复核 3 单。新设备上只有「普通版 + 升级」时先签普通版，再激活一次拿到联机版。全部候选都因型号规则被跳过时，返回对应的 409 而不是「没有可用授权」。
- **创作者**：直接拿最高型号。
- 插件把服务端的错误文案原样显示，不需要额外映射。

手环侧（`packages/vela`）：

- 激活快照 `snapshot()` 多了 `edition`：已激活且许可证带型号时是型号编号（如 `"online"`），否则为 `""`。应用按 `activated && edition === "online"` 之类的条件解锁内容。
- 安装许可证时型号取自解读出的载荷，写进 v2 记录 `{token, device, licenseId, edition}`。
- 型号字段之前写的旧记录没有 `edition` 键，启动时只把令牌载荷做 base64url → JSON 解码取出型号（不验签、不碰设备服务、不写盘），读不出就是 `""`。
- 已激活普通版时收到编号不同的联机版许可证，照常解读、落盘并覆盖旧记录；hello 回执在有型号时附带 `edition`（只供展示，插件不据此跳过安装）。
- `packages/license` 的 `validPayload` 接受可选 `edition`，出现时必须是符合上述格式的字符串，否则整份令牌无效。

## 激活

### 订单号与账号激活

插件主界面第一步是「用 AstroBox 账号激活」，不必等服务检查：

- **流程**：插件读取宿主已登录账号中已确认的爱发电绑定（`account.get-current`），把爱发电用户 ID 交给 `/api/account/products` 查购买情况，再用 `/api/account/activate` 签发。买家不用去翻订单号。
- **超时兜底**：读取账号要弹授权，宿主每次实时查询绑定（单项最多 10 秒）。插件设了 20 秒超时，超时就解锁界面，提示改用订单号激活。
- **复核与回执**：两个账号接口都不返回订单详情。服务端每次都向爱发电现场复核付款状态和商品匹配；回执、状态查询和私信沿用订单号激活的同一套流程。
- **设备型号**：Kovela 2.1.2 起，激活握手缺少型号或返回 `Vela ap`、`Dev Product` 等占位值时，插件只用所选设备的连接名称匹配内置机型表。匹配成功后在线回执和离线申请使用标准型号，不携带原始连接名、蓝牙尾码或「历史」标记。无法识别时省略型号，激活私信显示「未上报」。型号不参与设备绑定，历史回执不回写。
- **多份订单**：同一订单只绑定第一台设备，账号买过多份时，可以继续用下一份订单激活另一台设备。
- **限流**：宿主安装标识（`os.device-id`，形如 `ab-install-…`）随账号请求发给服务端，只用于限流。它不是硬件序列号，清除应用数据后会变。

> **信任边界**：`afdianUserId` 由插件提供，服务端无法验证调用者就是这个账号的主人。知道某个买家的爱发电用户 ID，就能用他还没绑定的订单激活一台设备。接口为此按 IP、账号和安装标识限流，并限制每份订单只绑一台设备。要彻底关掉这条路，删掉两个账号接口和插件里的账号激活按钮即可。

**创作者自用**：爱发电不允许创作者购买自己的商品，所以账号 ID 等于 `AFDIAN_USER_ID` 时，服务端不查订单，直接列出并签发全部可激活应用。

- 任意设备都可以，每台设备生成一条 `creator:<设备码>` 合成记录（`payment_status=0`），不会混进买家的订单；回执不发私信。
- 合成大西瓜的自定义权益也直接放行。
- 创作者 ID 是公开的，伪造它就能免费激活，这是已知并接受的取舍。

### 离线激活

买家的网络连不上 Kovela 时使用。买家这边只通过蓝牙和手环通信，由创作者在可用网络上核单签发；签发写入同一份设备绑定记录，令牌格式（`KV1`）和密钥都不变。

1. **买家取设备码**：换网后仍无法在线激活时，从「激活 → 离线激活」进入（连续点击服务状态徽标 5 次也行）。输入订单号、选择应用、连接手环后点「读取设备码并生成申请」。使用兑换码时订单号留空，复制设备码去官网兑换。设备码来自手环应用的握手，不是蓝牙 MAC。
2. **买家发申请**：点「复制申请」，把申请 JSON 通过爱发电私信等渠道发给创作者。申请里的订单号不是身份凭证，创作者仍须确认对方就是订单买家。
3. **创作者签发**：在 `/admin` 导入申请并签发；也可以把申请存成 `request.json`，在仓库里运行：

   ```bash
   pnpm license:issue --request request.json --output license.json
   ```

   命令通过 `/api/config`、`/api/orders/lookup`、`/api/activate` 核实付款状态、商品和设备绑定，默认访问线上域名：
   - 可用 `--origin` 指定可信代理；本地验证允许回环 HTTP。
   - 已有的输出文件不会被覆盖。同一设备重发时换个文件名，服务端返回原许可证。
   - 不同设备、未完成订单、商品不符或签名异常时，都不会导出许可证。
4. **买家导入**：选择 `license.json`，或粘贴文件内容、原始 `KV1` 授权串，点「导入并激活」。手环核对应用和设备指纹，确认属于本机后保存。

几点限制：

- **权限**：剪贴板操作用宿主的 `clipboard.read` 和 `clipboard.write` 权限，选文件会打开系统文件选择器。
- **内容**：许可证文件不含会话、回执令牌或签名私钥。
- **回执**：离线导入不提交服务器回执，所以服务端只记录「已签发」，不会当作已安装，也不发激活成功私信。
- **撤销**：已签发的离线许可证无法远程撤销。
- **隐私**：申请和许可证含订单与设备信息，不要提交到公开仓库。

### 管理控制台

部署前应用全部 D1 迁移（含 `0026_pause_legacy_imports.sql` 和 `0027_afdian_import_budget.sql`），再部署 Worker 和网站。升级会暂停运行中的历史导入并保留进度。开发机执行 `pnpm --filter @kovela/worker db:local`。插件公告和无订单复制设备码需要重新构建并安装插件。

- **官网鸣谢**：`/sponsors` 只统计交易成功、有实付且非兑换的订单。购买爱发电常规方案（不含自选金额）的列入会员；匹配 Kovela 快应用或 AstroBox 转发方案及其 SKU 的列入表盘 / 快应用。按爱发电账号去重，两类都买过只列入会员，不要求会员仍在有效期内。官网展示爱发电头像和脱敏昵称，头像不可用时显示默认图标。昵称缺失或只有一个字的只计入匿名人数，不展示头像。
- **表情球徽章**：实付会员订单须匹配爱发电赞助者资料中尚未到期或永久有效的会员方案。过期或无法确认有效期时保留鸣谢，不展示徽章。有效期内按累计实付月数展示新会员、2 个月、3 个月、6 个月、1 年或 2 年徽章，缺少月数时显示基础款。开通和续费通知核单成功后刷新对应赞助者资料，无需为此重扫历史订单。
- **商品与型号**：按 Kovela 商品目录与 AstroBox 转发配置区分授权来源。AstroBox 整个方案转发时匹配全部型号，指定 SKU 时只标记选中的型号。其余常规方案显示为「会员赞助方案」，无法识别的显示为「未关联应用」。

- **D1 用量**：在 Worker 的「变量和机密」中设置上面的账户 ID 和分析令牌。登录页输入管理密钥后点「仅查看 D1 用量」，无需访问 D1；正常登录后也可从侧栏查看。数据来自 [Cloudflare Analytics](https://developers.cloudflare.com/d1/observability/metrics-analytics/)，是全账户当天的读写行数，可能有延迟。按免费版每日 500 万行读、10 万行写显示，北京时间 08:00 重置。配置后，任一用量达到 80% 或监控查询失败，历史导入会在下一次额度检查时暂停，「查询历史统计」也会被阻止。判断最多复用 60 秒；恢复后手动继续。未配置时只有独立批次上限，不能判断账户剩余额度。
- **账号与同步**复用 Worker 的 `AFDIAN_USER_ID` 和 `AFDIAN_TOKEN`。自动同步每 15 分钟复用补单扫描结果更新近期订单，分批检查历史缺项，不自动全量刷新赞助者和商品。按需选择单项，优先「继续」而非「从头同步」。历史导入共享每天 128 批的上限，达到上限后等北京时间 08:00 重置再继续。查看进度不扫描历史订单；「查询历史统计」会扫描历史订单。线上每分钟推进一个批次，本地可点「处理下一批」。关页面不会停任务；「暂停全部并关闭自动同步」保留进度，不影响订单通知、发货和正常补单。历史导入不签发、不改绑、不触发购买私信。
- **概览与收入分析**按北京时间和爱发电订单创建时间统计，缺失时间以本地入库时间估算。统计已同步的全部已完成订单，包括未关联本地应用的爱发电商品，不含自用和赠送；未知金额不计入合计，零元兑换保留。实付按订单号去重，不是结算余额；多应用或多型号组合订单不重复分摊。复购率为区间内至少两笔正额订单的买家占付费买家的比例。新客以已同步的首次正额订单为准。月度报表等可导出 CSV。
- **赞助者与买家**用爱发电用户 ID 关联，平台累计赞助为折扣前口径，与订单实付分开。进入买家档案可查授权、录入内部备注、编辑快捷回复和确认发送售后私信；只显示本系统的发送记录，不读取爱发电收件箱。同步不保存收货地址和手机号码。**商品与型号**按已配置及订单中的方案 ID 查询 `query-plan`，用于展示价格、库存和 SKU 匹配；方案不可用时保留订单，不能自动改变授权规则。
- **订单管理**可按订单、买家、商品、档位与日期筛选和导出。输入完整订单号可向爱发电重新核单并补录。**激活诊断**只核验，不签发。**授权与换机**可添加备注、标记异常、登记换机原因并重新绑定。请先核实买家；换机清除旧会话，但无法撤销旧手环上的离线许可证。升级包需先在新设备绑定基础版。
- **私信与补单**可查失败原因、重试、手动补单和查看最近 20 次扫描。模板用于新引导消息，保留一个 `{引导}`。已发送引导需要明确选择补发。**服务监控**展示可用配置、最近补单、排队情况及按小时汇总的接口请求、HTTP 失败与平均耗时。统计按非 OPTIONS API 请求异步写入 D1，正常补单时清理一周前记录。**操作日志**记录管理员登录与管理写入；当前只有共享密钥，不能区分使用者。
- **成绩与玩家**可按榜单周期、型号和异常范围筛选。隐藏某次成绩同步影响它占据的总榜与型号榜记录，恢复不会取消玩家自己的隐私设置。封禁限制后续提交，不自动删除历史成绩。
- **公告管理**支持定时上下线、游戏标签和插件版本筛选。指定版本的公告不在官网显示。插件对游戏公告仅在当前候选或已选应用匹配时显示。正文支持换行和 `**粗体**`，不解析 HTML。
- **兑换码**按游戏、档位、有效期和每码设备数生成，完整码只在生成时显示，立即导出并妥善保管。作废只阻止新增兑换。买家在插件「离线激活」中留空订单号、选应用、读取并复制设备码，打开 `/redeem`，填写兑换码和设备码，回插件粘贴授权串或导入 JSON。同一设备重复领取不占用新名额。合成大西瓜自定义属于插件账号权益，不可兑换手环许可证。

### 管理员签发

访问 `/admin`，输入管理员密钥后，可以粘贴或上传买家的申请 JSON，也可以手填订单号、应用和设备码。确认买家身份后核单签发，再下载许可证 JSON 或复制授权串。

- **密钥保管**：密钥只保存在页面内存里，刷新或退出后要重新输入；不会出现在 URL、本地存储或构建产物里。
- **接口**：`POST /api/admin/session`、`POST /api/admin/licenses`，请求头带 `Authorization: Bearer <ADMIN_KEY>`。
- **签发规则**：签发同样核实订单已完成、商品匹配，并沿用在线激活的设备绑定。同一设备重发返回原许可证，不同设备拒绝，也不提交安装回执。

生成密钥：运行 `pnpm admin:key`，密钥保存在未跟踪的 `.secrets/admin-key.vars`，已有文件不会被覆盖。

- 本地 `.dev.vars` 里还没有 `ADMIN_KEY` 时，会自动追加进去。
- 生产环境在 `apps/worker` 下执行 `pnpm exec wrangler secret put ADMIN_KEY`，填入该文件里的值。

### 合成大西瓜自定义权益

游戏本体、内置皮肤、图片传输和手环保存都免费，购买只解锁换肤插件里的自定义图片导入。换肤插件在独立仓库 `../kovela-watermelon`；通用 Kovela 插件查到西瓜订单时，只提示使用换肤插件，不给手环装许可证。商品 ID `com.komoridev.watermelon` 和爱发电商品 `3187fe28c08a11f1805c52540025c377` 保持不变。

`POST /api/watermelon/entitlement`：

- **请求与响应**：接收 `{afdianUserId}`，返回 `{productId, afdianUserId, entitled}`。
- **判定方式**：从 `purchases.buyer_id` 找到这个爱发电用户的 `entitlements`，再向爱发电核对付款状态。旧的设备绑定不影响账号权益。
- **不返回的内容**：订单详情、签名许可证和设备信息都不返回。
- **信任边界**：和账号激活一样不认证调用者。换肤插件只信任宿主返回的已绑定爱发电 ID，每次导入和确认都复查。将来如果需要服务端资源授权，可以接入爱发电 OAuth。

### 手环侧不做签名校验

手环只解读 `KV1` 令牌的结构、应用和设备指纹（`packages/license` 的 `decodeLicense`），不校验签名。

**代价**：任何能向手环发 interconnect 消息的人（改过的插件、自己写的插件），都能推送一份字段合法但没付费的令牌，手环会照单收下。付费墙不再由设备端强制。

**为什么还签名**：服务端仍签发带 Ed25519 签名的令牌，`pnpm license:issue`、Worker 测试和 `verifyLicense` 照常做完整校验。

**恢复验签**只需两步，不用换密钥或令牌格式：

1. 把 `packages/vela/src/index.js` 里的 `decodeLicense` 换回 `verifyLicense`，并把公钥参数接回 `scripts/prepare-vela.mjs` 和 `createActivation`。
2. 重新生成并发布手环应用。

想在设备上加一道更轻的门槛，可以先确认 `@system.crypto` 的 RSA-SHA256 验签在目标机型上可用（原生秒级完成）。

`packages/vela/src/public-key.js` 目前不进入手环产物，只用于 `license:issue` 自检和将来恢复验签。更换签名私钥时必须同步更新它，否则自检会失败。

### 激活链路的等待时间

一次激活要经过插件、Worker、手环三段，每段的等待都算在用户头上。实现上遵循两条原则：先出界面再发请求；已知的结论不重复外呼。

- **插件**：点击后先受理任务，再执行网络请求和设备操作。关闭页面不会停止已加载插件的任务；重新打开可查看当前进度。停用插件、重启 AstroBox 与关闭页面不同，不保证恢复正在进行的任务；遇到超时先核对手环结果再决定是否重试。
- **手环收到 hello**：结论未出时先记下，读出结论立刻回执，不让插件白等一个 2 秒的重发周期。`retry()` 在途超过 1.5 秒才放弃重来，健康但慢的读取不受影响。
- **手环读取顺序**：指纹读取和机型读取串行进行。`getDeviceId`/`getInfo` 和存储请求并发时，真机系统服务可能约半分钟不响应。先发送设备回执再读机型，首次握手没带型号时由插件按所选设备匹配。
- **激活页看门狗**：每节 2.5 秒、共四节。页面可见时应用级定时器不运行，存储回调丢失时只能靠页面驱动重读。
- **写入窗口**：安装包写入等待 4 轮 × 12 秒。手环落盘前要读指纹、写存储，窗口太窄会把正在写入的激活误判为超时。
- **`NOT_READY`**：手环回这个状态，只表示还没轮到（指纹未就绪，或上一个安装包正在落盘）。插件继续等下一轮，不算失败，也不发失败私信。

## AstroBox 插件（`plugins/astrobox`）

### 安装与存储

Kovela 2.3 使用 AstroBox [API Level 5](https://abox.run/docs/plugin-development/v5)，需要 AstroBox 2.3.0 或更新版本。直接安装 `Kovela.abp`，登录 AstroBox 并开启排行榜即可同步公开成绩。

设置、管理凭据和本地排行榜保存在宿主的[持久化目录](https://abox.run/en/docs/plugin-development/v5/storage)，同标识的 V5 插件覆盖更新时保留。旧版安装目录中的数据不会自动转入。卸载或清除数据前请备份管理凭据；凭据备份不包含本地成绩、进度或设置。

### 界面与行为

- **界面**：「激活」验证购买或导入许可证，「排行榜」查看成绩，「我的」管理资料、隐私、备份与服务设置。界面跟随 AstroBox 外观，并适配宿主返回键和安全区域。
- **流程**：第一屏同时给出「AstroBox 账号一键激活」（推荐）和「爱发电订单号」两条路；订单或账号里有多个应用时整行点选；写入页的设备卡片在激活后原地换成进度时间线，失败的那一步标红，「重试」从那一步继续。只有一台手环时直接显示设备，不给下拉框。
- **服务状态徽标**：打开插件时请求 `/api/config`，之后每分钟复查，查订单和激活期间暂停，离线模式停止探测。探测和在线激活都使用 12 秒连接超时、20 秒总超时（含读取响应）。连接失败、超时或响应未收完整时只显示灰色「连接不稳」，不自动展开横幅，可继续在线激活。点击徽标可查看原因并「重新检测」，不会重新提交订单或激活请求。服务端错误、响应格式异常或配置未就绪时显示红色「服务异常」。检测或业务请求成功后恢复正常，迟到的检查结果不会覆盖更新的业务状态。订单号错误、设备通信错误不算服务异常。
- **iOS 连接提示**：iOS 上小米运动健康会和 AstroBox 抢手环的蓝牙。在线激活连上手环之前，以及离线取设备码、导入许可证时，插件显示「iOS 连接提示」：请用户在 iPhone「设置 → 小米运动健康」中关闭蓝牙权限，并从后台划掉它。
- **不推送通知**：实时活动和普通通知在真机上都会让手环重启，相关代码和 `notification` 权限已整体删除，激活进度只在插件界面显示。

### 构建

需要 Rust stable、Node.js 22.12+、pnpm 10 和 Python 3.10+。Web SDK 和 WIT 的来源与固定版本见 [`vendor/sources.json`](plugins/astrobox/vendor/sources.json)。

```bash
rustup target add wasm32-wasip2
pnpm install --frozen-lockfile
pnpm dev:plugin          # Vite 开发服务器，完整交互需要宿主提供 Web SDK 会话
pnpm build:plugin:web    # 类型检查并生成单文件 HTML
pnpm build:plugin        # 编译并校验 plugins/astrobox/dist/beta/Kovela.abp
cargo test --manifest-path plugins/astrobox/Cargo.toml --locked --lib
```

本地构建与 CI 只生成一个 V5 安装包 `Kovela.abp`。预览包与正式版使用相同的插件标识，直接导入可能覆盖现有安装。请在独立的 AstroBox 环境中使用测试账号和设备验证授权、双设备定向收发、关闭页面后同步、离线写入、回执丢失、管理凭据恢复及覆盖升级和回退。预览包不进入 `index.txt`。

### 上架官方插件源

官方插件源的聚合脚本（[AstroBox-NG-Plugin-Repo](https://github.com/AstralSightStudios/AstroBox-NG-Plugin-Repo) 的 `generate-index`）每 4 小时通过匿名 raw URL 抓取一次产物，所以仓库必须公开，产物必须提交进 Git。

- 根目录的 [`index.txt`](index.txt) 列出存放 `manifest.json` 的目录（`plugins/astrobox/dist/kovela`）；空行和 `#` 开头的行会被忽略。
- 上游仓库的 `index.txt` 里登记的入口是 `https://raw.githubusercontent.com/KomoriDev/kovela/refs/heads/main/`。
- 正式发布前核对 SDK 许可、对应源码、商店实装的 Web 入口和持久化目录。完成真机验收后，同步提高 `manifest.json`、`Cargo.toml` 和 `Cargo.lock` 的版本并推送到 `main`。[`plugin.yml`](.github/workflows/plugin.yml) 测试和打包通过后，若正式版本号高于商店版本，就自动更新插件源。其他分支、拉取请求、同版、旧版和预发布版仅生成预览包。
- 也可在 `main` 手动运行工作流，填写与源码一致且高于商店版本的正式版本号；留空仅生成预览包。

## 手环应用

共享激活代码只在 `packages/vela/src/` 修改，不要直接编辑各应用的 `src/activation/index.js`：

```bash
pnpm prepare:vela   # 为口袋台球、坦克动荡、愤怒的小鸟、斗地主、Minicraft、云野飞骑生成激活代码
pnpm build:vela     # 生成后依次构建上述应用（Minicraft 单独构建）
```

`prepare:vela` 也可以带路径参数，只生成指定的应用。合成大西瓜的免费通信模块从 `../kovela-watermelon` 的 `wearable/src/` 生成，不经过这里。

## 提交前检查

```bash
pnpm typecheck
pnpm test
```

不要提交 `.dev.vars`、`.secrets/`、`.env` 或签名私钥。仓库只保留许可证公钥。
