import type { MemberBadge } from "@kovela/protocol";
import original from "../../../../assets/emotion-badges/01-new.png";
import heartbeat from "../../../../assets/emotion-badges/02-months.png";
import energy from "../../../../assets/emotion-badges/03-months.png";
import sparkle from "../../../../assets/emotion-badges/06-months.png";
import sunshine from "../../../../assets/emotion-badges/12-months.png";
import cosmos from "../../../../assets/emotion-badges/24-months.png";

const badges = {
  1: { label: "新会员 · 原味球", image: original },
  2: { label: "会员 2 个月 · 心动球", image: heartbeat },
  3: { label: "会员 3 个月 · 能量球", image: energy },
  6: { label: "会员 6 个月 · 闪耀球", image: sparkle },
  12: { label: "会员 1 年 · 太阳球", image: sunshine },
  24: { label: "会员 2 年 · 宇宙球", image: cosmos },
} satisfies Record<MemberBadge, { label: string; image: string }>;

export function memberBadge(tier?: MemberBadge) {
  return typeof tier === "number" ? badges[tier] : undefined;
}
