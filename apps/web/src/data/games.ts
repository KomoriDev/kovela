export type Frame = "land" | "port";

export interface GameShot {
  src: string;
  caption: string;
  /** CSS object-position when the source crop differs from the band screen. */
  focus?: string;
}

/** Paid content sold on Afdian; absent for games that are entirely free. */
export interface Purchase {
  /** Label of the secondary call to action. */
  label: string;
  url: string;
}

interface ShowcaseItem {
  id: string;
  /** AstroBox resource id; also the Kovela product id for paid games. */
  productId: string;
  name: string;
  /** Latin display word painted behind the chapter. */
  word: string;
  tagline: string;
  description: string;
  facts: string[];
  cover: string;
  /** Keep edge-aligned lettering in frame and place the live preview opposite it. */
  coverLayout?: "text-left";
  logo: string;
  frame: Frame;
  shots: GameShot[];
  /** Page tint while the chapter is on screen, plus its signature accents. */
  tint: string;
  accent: string;
  accent2: string;
}

export interface Game extends ShowcaseItem {
  pricing: string;
  purchase?: Purchase;
}

interface WatchFace extends ShowcaseItem {
  compatibility: string;
  credit: string;
}

/** Afdian's buyer-side order list; order lookup links here while the Kovela service is off. */
export const AFDIAN_ORDERS_URL = "https://afdian.com/dashboard/order";

/** Deep link that opens the game's page in AstroBox's official resource source. */
export function astroboxUrl(productId: string): string {
  const query = new URLSearchParams({
    source: "resv2",
    id: productId,
    provider: "OfficialV2",
  });
  return `https://abox.run/open?${query}`;
}

export const games: Game[] = [
  {
    id: "skyherd",
    productId: "com.komoridev.skyherd",
    name: "云野飞骑",
    word: "SKY HERD",
    tagline: "松手起跳，套住下一位伙伴。",
    description:
      "骑着薄荷鹿冲进兽群，在空中按住屏幕换骑。让岩角牛撞开树桩，骑流金狐吸来金币，再把驯服的伙伴带回牧场开园。仅支持小米手环 9 Pro、10 / NFC、10 Pro、11 / NFC 的部分固件，请先安装匹配的 Kern 内核。",
    facts: ["3D 跑酷", "7 种坐骑", "需 Kern 内核", "最远骑行榜"],
    pricing: "¥4.99",
    purchase: {
      label: "爱发电支持",
      url: "https://afdian.com/item/9a33ee28060d11f2b3e0525400c8052f",
    },
    cover: "/games/skyherd/cover.webp",
    coverLayout: "text-left",
    logo: "/games/skyherd/logo.png",
    frame: "port",
    shots: [
      { src: "/games/skyherd/screenshot2.png", caption: "草甸 · 空中换骑" },
      { src: "/games/skyherd/screenshot3.png", caption: "驯服 · 流金狐" },
      { src: "/games/skyherd/screenshot6.png", caption: "牧场 · 开园收门票" },
    ],
    tint: "#e6f3ff",
    accent: "#145de0",
    accent2: "#087f76",
  },
  {
    id: "angrybirds",
    productId: "com.komoridev.angrybirds",
    name: "愤怒的小鸟",
    word: "ANGRY BIRDS",
    tagline: "拉满弹弓，从猪猪岛打到幽夜矿井。",
    description:
      "经典弹弓物理，适配全部小米 Vela 穿戴设备，手环上横屏开打。按住后拖拉开弹弓、松手发射，飞行中再点一下放技能。5 章 40 关、10 种小鸟，木、冰、石、TNT 各有克制。第一章免费体验，激活后解锁全部 40 关。",
    facts: ["5 章 40 关", "10 种小鸟", "手环横屏", "总星数榜"],
    pricing: "第一章免费",
    purchase: {
      label: "解锁全部关卡",
      url: "https://afdian.com/item/d6c41a82d55411f184b3525400c8052f",
    },
    cover: "/games/angrybirds/cover.png",
    logo: "/games/angrybirds/logo.png",
    frame: "land",
    shots: [
      { src: "/games/angrybirds/screenshot2.png", caption: "1-1 · 拉弓发射" },
      { src: "/games/angrybirds/screenshot-cover.png", caption: "5-8 · 幽夜矿井" },
      { src: "/games/angrybirds/screenshot1.png", caption: "第一章 · 猪猪岛" },
    ],
    tint: "#e9f1fb",
    accent: "#ff4b3a",
    accent2: "#ffb03b",
  },
  {
    id: "minicraft",
    productId: "com.komoridev.minicraft",
    name: "Minicraft",
    word: "MINICRAFT",
    tagline: "从一间木屋出发，去天空找巫师。",
    description:
      "在五层像素世界里砍树、下矿，也可以在河边钓鱼，给自己盖间木屋。想和朋友比一比？分享种子码，各自在同一张地图上挑战五分钟。挑战单独存档，不会打断你的冒险。",
    facts: ["像素生存", "采集建造", "离线同图挑战", "图鉴与成就"],
    pricing: "付费",
    purchase: {
      label: "爱发电支持",
      url: "https://afdian.com/item/d3f7f2eceb3411f1938a5254001e7c00",
    },
    cover: "/games/minicraft/cover.webp",
    logo: "/games/minicraft/logo.png",
    frame: "land",
    shots: [
      { src: "/games/minicraft/screenshot1.png", caption: "河边 · 收竿时刻" },
      { src: "/games/minicraft/screenshot2.png", caption: "建造 · 林间木屋" },
      { src: "/games/minicraft/screenshot3.png", caption: "工作台 · 制作提灯" },
    ],
    tint: "#e8f2dc",
    accent: "#387d2c",
    accent2: "#137c82",
  },
  {
    id: "billiard",
    productId: "com.komoridev.billiard",
    name: "口袋台球",
    word: "BILLIARD",
    tagline: "手腕一抬，和朋友开一桌。",
    description:
      "八球、追分、斯诺克和练习，四种玩法随你选。滑动瞄准，沿屏幕边缘微调方向，按住蓄力，松手出杆。可以挑战电脑、和朋友同屏轮流打，也可以在两台支持 Astrolink 的设备上蓝牙对战。",
    facts: ["四种玩法", "双人同屏", "蓝牙联机", "斯诺克清台榜"],
    pricing: "付费",
    purchase: {
      label: "爱发电支持",
      url: "https://afdian.com/item/034b2c98b83c11f1a14452540025c377",
    },
    cover: "/games/billiard/cover.png",
    logo: "/games/billiard/logo.png",
    frame: "port",
    shots: [
      { src: "/games/billiard/screenshot1.png", caption: "开球 · 可瞄准" },
      { src: "/games/billiard/screenshot2.png", caption: "蓄力 · 力度 100%" },
      { src: "/games/billiard/screenshot3.png", caption: "八球 · 清台打黑八" },
    ],
    tint: "#e7f3ef",
    accent: "#1a9a72",
    accent2: "#2f7dff",
  },
  {
    id: "landlord",
    productId: "com.komoridev.landlord",
    name: "斗地主",
    word: "DOU DI ZHU",
    tagline: "抢一回地主，或是吹一把牛。",
    description:
      "点选牌块，上划出牌。除了三人斗地主，还能在「吹牛」里扣着牌报点数，猜猜对方说的是真是假。前 3 局免费体验，普通版支持人机对战和同屏轮流。联机版还能通过蓝牙让附近 2～3 台支持 Astrolink 的设备同桌。",
    facts: ["斗地主 · 吹牛", "同屏轮流", "蓝牙联机", "记牌器"],
    pricing: "前 3 局免费",
    purchase: {
      label: "选择版本",
      url: "https://afdian.com/item/a9dc39f0e08511f1bddc52540025c377",
    },
    cover: "/games/landlord/cover.webp",
    logo: "/games/landlord/logo.png",
    frame: "land",
    shots: [
      { src: "/games/landlord/screenshot1.png", caption: "斗地主 · 选牌" },
      { src: "/games/landlord/screenshot2.png", caption: "吹牛 · 跟牌还是开牌" },
      { src: "/games/landlord/screenshot3.png", caption: "吹牛 · 揭晓底牌" },
    ],
    tint: "#fbede3",
    accent: "#c5302a",
    accent2: "#b26513",
  },
  {
    id: "breakout",
    productId: "com.komoridev.breakout",
    name: "打砖块",
    word: "BREAKOUT",
    tagline: "接住一颗球，或是弹出一整串。",
    description:
      "经典模式里，左右移动挡板接球，捡起道具，清完一屏再来一屏。切到弹射模式，按住瞄准，松手让球沿墙反弹。穿过绿圈就能多一颗球，别让数字砖块压到底线。",
    facts: ["经典接球", "数字弹射", "五种配色", "触控条操控"],
    pricing: "免费",
    cover: "/games/breakout/cover.webp",
    coverLayout: "text-left",
    logo: "/games/breakout/logo.png",
    frame: "port",
    shots: [
      { src: "/games/breakout/screenshot1.png", caption: "弹射 · 预判反弹" },
      { src: "/games/breakout/screenshot2.png", caption: "经典 · 准备发球" },
    ],
    tint: "#e5f1ff",
    accent: "#245bc2",
    accent2: "#7050c6",
  },
  {
    id: "tank-turmoil",
    productId: "com.komoridev.tankturmoil",
    name: "坦克动荡",
    word: "TANK TURMOIL",
    tagline: "迷宫拐个弯，局势就变了。",
    description:
      "在全屏迷宫里和电脑一对一较量。拖动时摇杆出现在指尖，松手就停。墙面会让弹道拐弯，小心迎面弹回来的那一颗。四档难度之外，还能单独调整对手的反应和移动速度。",
    facts: ["迷宫对战", "四档难度", "自定义对手", "深浅主题"],
    pricing: "付费",
    purchase: {
      label: "爱发电支持",
      url: "https://afdian.com/item/285dd096af2511f1ac1552540025c377",
    },
    cover: "/games/tank-turmoil/cover.webp",
    logo: "/games/tank-turmoil/logo.png",
    frame: "port",
    shots: [
      { src: "/games/tank-turmoil/screenshot1.png", caption: "迷宫 · 红黑对局" },
      { src: "/games/tank-turmoil/screenshot2.png", caption: "移动 · 虚拟摇杆" },
    ],
    tint: "#ebeef4",
    accent: "#ce3447",
    accent2: "#3257bc",
  },
  {
    id: "tic-tac-toe",
    productId: "com.komoridev.tictacgo",
    name: "游击井字棋",
    word: "TIC-TAC-GO",
    tagline: "你也是棋盘上的一个圈。",
    description:
      "这次不用落子，而是一步步推动棋子。把自己和另外两个圈横着或竖着连起来就能过关。叉也可以推，可别让三个叉先连成线。走错能撤一步，中途退出也能接着下。",
    facts: ["推棋解谜", "100 关", "单步撤销", "自动存档"],
    pricing: "免费",
    cover: "/games/tic-tac-toe/cover.webp",
    logo: "/games/tic-tac-toe/logo.png",
    frame: "port",
    shots: [
      { src: "/games/tic-tac-toe/screenshot1.png", caption: "第一关 · 推棋" },
      { src: "/games/tic-tac-toe/screenshot2.png", caption: "过关 · 三圈连线" },
    ],
    tint: "#fbefdd",
    accent: "#a65322",
    accent2: "#9a4c67",
  },
  {
    id: "projectile",
    productId: "com.komoridev.projectile",
    name: "抛",
    word: "PĀO",
    tagline: "极简物理，一道弧线。",
    description:
      "小球绕环转动，点按沿切线抛出。落回同一个环可以继续，接住前方新环按前进距离计分，落出边界即结束。一指操作，越抛越远。",
    facts: ["极简物理", "单指操作", "横屏", "免费"],
    pricing: "免费",
    cover: "/games/projectile/cover.png",
    logo: "/games/projectile/logo.png",
    frame: "land",
    shots: [
      { src: "/games/projectile/screenshot1.png", caption: "绕环 · 等待时机" },
      { src: "/games/projectile/screenshot2.png", caption: "暂停 · 最高纪录" },
    ],
    tint: "#efecf8",
    accent: "#e46fb0",
    accent2: "#6b9cf2",
  },
  {
    id: "watermelon",
    productId: "com.komoridev.watermelon",
    name: "合成大西瓜",
    word: "WATERMELON",
    tagline: "一颗一颗，合出那颗大西瓜。",
    description:
      "瞄准空隙放下水果，让相同的两颗碰在一起。堆得太高就用小锤子救场，退出后还能接着合。游戏、内置皮肤与图片传输免费；想把水果换成自己的照片，可单独解锁插件的图片导入功能。",
    facts: ["11 种水果", "自动存档", "三种道具", "单局最高分榜"],
    pricing: "免费 · 导入付费",
    purchase: {
      label: "解锁自定义图片",
      url: "https://afdian.com/item/3187fe28c08a11f1805c52540025c377",
    },
    cover: "/games/watermelon/cover.png",
    logo: "/games/watermelon/logo.png",
    frame: "port",
    shots: [
      { src: "/games/watermelon/screenshot1.png", caption: "最高 376" },
      {
        src: "/games/watermelon/screenshot3.png",
        caption: "合成进行中",
        focus: "center bottom",
      },
    ],
    tint: "#ecf5e8",
    accent: "#ff5d74",
    accent2: "#5fd38a",
  },
];

export const watchFaces: WatchFace[] = [
  {
    id: "emotion-balls",
    productId: "979887660254",
    name: "表情球",
    word: "EMOTION BALLS",
    tagline: "点一下会害羞，走满一万步会庆祝。",
    description:
      "球球住在小时和分钟之间。每走 1000 步，身边就亮起一颗珠子。晃动手腕，它会跟着摇摆；电量低了，它也会犯困。轻点时间，可以切换冒号和叠层两种布局。",
    facts: ["重力互动", "步数进度", "息屏显示", "充电动画"],
    compatibility:
      "AstroBox 适配小米手环 9、9 Pro、10、10 Pro、11，Xiaomi Watch S3、S4、S5 及 REDMI Watch 6。除 S3 外，侧放还可变成床头钟。REDMI Watch 5 系列不支持 Lua 表盘。",
    credit: "非官方同人表盘 · 球球形象与表情设计归 Emotion Gallery 作者所有",
    cover: "/watchfaces/emotion-balls/cover.webp",
    logo: "/watchfaces/emotion-balls/logo.png",
    frame: "port",
    shots: [
      { src: "/watchfaces/emotion-balls/goal.png", caption: "步数达标" },
      { src: "/watchfaces/emotion-balls/tap.png", caption: "轻点 · 害羞" },
      { src: "/watchfaces/emotion-balls/charging.png", caption: "充电中" },
      { src: "/watchfaces/emotion-balls/night.png", caption: "夜间 · 入睡" },
    ],
    tint: "#eeeafa",
    accent: "#6242bf",
    accent2: "#984272",
  },
];

// Only the showcase mixes resource types. Ranking, purchases and blog lookups use games.
export const catalog = [
  ...games.map((game) => ({ ...game, kind: "game" as const })),
  ...watchFaces.map((face) => ({ ...face, kind: "watchface" as const })),
];
export type CatalogItem = (typeof catalog)[number];
export const catalogStats = [
  { value: String(games.length).padStart(2, "0"), label: "款腕上游戏" },
  { value: String(watchFaces.length).padStart(2, "0"), label: "款互动表盘" },
];

export const heroShots = {
  land: catalog.filter((item) => item.frame === "land").map((item) => item.shots[0]),
  port: catalog.filter((item) => item.frame === "port").map((item) => item.shots[0]),
};

export function gameById(id: string): Game {
  const game = games.find((item) => item.id === id);
  if (!game) throw new Error(`Unknown game: ${id}`);
  return game;
}

/** Products that unlock a plugin entitlement instead of a device-bound license. */
export const ENTITLEMENT_ONLY = new Set(["com.komoridev.watermelon"]);
