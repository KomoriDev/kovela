<script setup lang="ts">
import { computed, onMounted, reactive, ref } from "vue";
import { useAdmin, stamp, mask, exportCsv } from "../admin";
import Pager from "./ConsolePager.vue";
import NoticeText from "./NoticeText.vue";
import type { MemberBadge } from "@kovela/protocol";
import MemberAvatar from "./MemberAvatar.vue";
const props = defineProps<{ mode: string }>();
const { run, busy, call, page, products, error, notice } = useAdmin();
interface Score {
  seq: number;
  player: string;
  name: string;
  mask_name: number;
  mask_avatar: number;
  avatar_hash: string;
  badge?: MemberBadge;
  hidden: number;
  suppressed: number;
  banned_until: number;
  device_model: string;
  game: string;
  game_name: string;
  board: string;
  achieved_at: number;
  value: number;
  ceiling: number;
  floor: number;
}
function scoreAvatar(score: Score) {
  return score.avatar_hash && !score.hidden && !score.mask_avatar
    ? `/api/kovela-rank/v1/avatars/${score.avatar_hash}.jpg`
    : undefined;
}
interface Voucher {
  id: number;
  hint: string;
  batch: string;
  product: string;
  edition: string;
  expires: number;
  capacity: number;
  used: number;
  disabled: number;
}
interface Notice {
  id: number;
  category: string;
  title: string;
  content: string;
  product: string;
  version: string;
  starts: number;
  ends: number;
  enabled: number;
}
interface List<T> {
  items: T[];
  more: boolean;
}
interface Gifts extends List<Voucher> {
  products: {
    id: string;
    name: string;
    editions: { id: string; name: string }[];
  }[];
}
const scores = ref<Score[]>(),
  gifts = ref<Gifts>(),
  notices = ref<Notice[]>(),
  more = ref(false);
const search = reactive({ query: "", filter: "", period: "all", model: false });
const draft = reactive({
  batch: "",
  product: "",
  edition: "",
  count: 1,
  capacity: 1,
  expires: "",
});
const editions = computed(
  () =>
    gifts.value?.products.find((p) => p.id === draft.product)?.editions ?? [],
);
const codes = ref<string[]>([]),
  claims = ref<{ device: string; at: number; order_no: string }[]>(),
  hint = ref("");
const selected = ref<Score>(),
  reason = ref(""),
  change = ref("");
const form = ref<Notice>(),
  start = ref(""),
  end = ref("");
async function load(n: number) {
  const data = { ...search, page: n };
  if (props.mode === "scores") {
    const result = await call<List<Score>>("scores", data);
    scores.value = result.items;
    more.value = result.more;
  } else if (props.mode === "vouchers") {
    const result = await call<Gifts>("vouchers", data);
    gifts.value = result;
    more.value = result.more;
  } else {
    const result = await call<List<Notice>>("notices", data);
    notices.value = result.items;
    more.value = result.more;
  }
  page.value = n;
}
function edit(item?: Notice) {
  form.value = item
    ? { ...item }
    : {
        id: 0,
        title: "",
        content: "",
        product: "",
        category: "通知",
        version: "",
        starts: 0,
        ends: 0,
        enabled: 1,
      };
  start.value = item ? stamp(item.starts).replace(" ", "T") : "";
  end.value = item?.ends ? stamp(item.ends).replace(" ", "T") : "";
}
function save() {
  const item = form.value;
  if (!item) return;
  run(async () => {
    await call("notice", {
      ...item,
      starts: start.value
        ? Date.parse(start.value + "+08:00") / 1000
        : Math.floor(Date.now() / 1000),
      ends: end.value ? Date.parse(end.value + "+08:00") / 1000 : 0,
    });
    form.value = undefined;
    await load(0);
  }, "已保存公告");
}
function remove(id: number) {
  if (confirm("永久删除这条公告？"))
    run(async () => {
      await call("remove", { id });
      form.value = undefined;
      await load(0);
    }, "已删除");
}
function generate() {
  if (codes.value.length && !confirm("请先导出上批兑换码。确认覆盖？")) return;
  run(async () => {
    codes.value = (
      await call<{ codes: string[] }>("generate", {
        ...draft,
        expires: Date.parse(draft.expires + "+08:00") / 1000,
      })
    ).codes;
    search.query = "";
    await load(0);
  }, "已生成，请立即保存兑换码");
}
function disable(v: Voucher) {
  if (confirm(`作废尾号 ${v.hint} 的未使用名额？`))
    run(async () => {
      await call("void", { id: v.id });
      await load(page.value);
    }, "已作废剩余名额");
}
function moderate() {
  const s = selected.value;
  if (!s || !confirm(`确认对 ${s.name} 执行「${change.value}」？`)) return;
  run(async () => {
    await call("moderate", {
      seq: s.seq,
      player: s.player,
      change: change.value,
      reason: reason.value,
    });
    selected.value = undefined;
    await load(page.value);
  }, "管理操作已记录");
}
onMounted(() => run(() => load(0)));
</script>
<template>
  <div class="stack" :aria-busy="busy">
    <p class="alert" role="alert" v-if="error">{{ error }}</p>
    <p class="ok" role="status" v-if="notice">{{ notice }}</p>
    <template v-if="mode === 'scores'">
      <form
        class="card"
        @submit.prevent="
          selected = undefined;
          run(() => load(0));
        "
      >
        <input
          v-model.trim="search.query"
          aria-label="搜索成绩"
          placeholder="昵称、玩家 ID、游戏、榜单或设备型号"
        />
        <div class="row">
          <select v-model="search.period" aria-label="榜单周期">
            <option value="all">总榜</option>
            <option value="week">本周</option>
            <option value="day">今日</option></select
          ><select v-model="search.filter" aria-label="成绩状态">
            <option value="">全部成绩</option>
            <option value="risk">达到上限或超出范围</option>
            <option value="hidden">已隐藏</option>
            <option value="ban">封禁中</option></select
          ><label class="check"
            ><input type="checkbox" v-model="search.model" />按型号展开</label
          ><button class="primary" :disabled="busy">查询</button>
        </div>
      </form>
      <form v-if="selected" class="card" @submit.prevent="moderate">
        <h2 class="row">
          <MemberAvatar :src="scoreAvatar(selected)" :badge="selected.badge" :size="34" />
          {{ selected.name }} · {{ selected.value }}
        </h2>
        <p class="mono">{{ selected.player }}</p>
        <p class="muted">
          隐藏成绩作用于同一次提交的各周期和型号榜，不改变玩家隐私设置。封禁仅暂停提交。
        </p>
        <select v-model="change" required aria-label="管理操作">
          <option
            v-for="c in [
              selected.suppressed ? '恢复成绩' : '隐藏成绩',
              selected.mask_name ? '恢复昵称' : '隐藏昵称',
              selected.mask_avatar ? '恢复头像' : '隐藏头像',
              ...(selected.banned_until > Date.now() / 1000
                ? ['解除封禁']
                : ['封禁七天', '永久封禁']),
            ]"
            :key="c"
          >
            {{ c }}
          </option></select
        ><input
          v-model.trim="reason"
          placeholder="操作原因"
          required
          maxlength="180"
        />
        <div class="row">
          <button class="danger" :disabled="busy">确认操作</button
          ><button type="button" @click="selected = undefined">取消</button>
        </div>
      </form>
      <section class="card">
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>玩家</th>
                <th>游戏 / 榜单</th>
                <th>成绩</th>
                <th>设备型号</th>
                <th>达成时间</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="s in scores" :key="s.seq">
                <td>
                  <div class="row">
                    <MemberAvatar :src="scoreAvatar(s)" :badge="s.badge" :size="26" />
                    {{ s.name }}
                  </div>
                  <small
                    >{{ s.hidden ? "玩家私密 " : ""
                    }}{{ s.banned_until > Date.now() / 1000 ? "封禁中 " : ""
                    }}{{ s.suppressed ? "成绩隐藏" : "" }}</small
                  >
                </td>
                <td>{{ s.game_name || s.game }} / {{ s.board }}</td>
                <td>
                  {{ s.value }}
                  <small
                    v-if="
                      s.ceiling && (s.value >= s.ceiling || s.value < s.floor)
                    "
                    >待复核</small
                  >
                </td>
                <td>{{ s.device_model || "—" }}</td>
                <td>{{ stamp(s.achieved_at / 1000) }}</td>
                <td>
                  <button
                    @click="
                      selected = s;
                      change = s.suppressed ? '恢复成绩' : '隐藏成绩';
                      reason = '';
                    "
                  >
                    管理
                  </button>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!scores?.length">没有匹配的成绩</p>
      </section>
    </template>
    <template v-if="gifts">
      <form class="card" @submit.prevent="generate">
        <div class="row">
          <h2>生成兑换码</h2>
          <a href="/redeem" target="_blank" rel="noopener" class="ok"
            >打开兑换页</a
          >
        </div>
        <div class="row">
          <label
            >批次名称<input
              v-model.trim="draft.batch"
              maxlength="60"
              required /></label
          ><label
            >应用<select
              v-model="draft.product"
              required
              @change="draft.edition = ''"
            >
              <option value="" disabled>选择应用</option>
              <option v-for="p in gifts.products" :key="p.id" :value="p.id">
                {{ p.name }}
              </option>
            </select></label
          ><label v-if="editions.length"
            >档位<select v-model="draft.edition" required>
              <option value="" disabled>选择档位</option>
              <option v-for="e in editions" :key="e.id" :value="e.id">
                {{ e.name }}
              </option>
            </select></label
          >
        </div>
        <div class="row">
          <label
            >生成数量<input
              v-model.number="draft.count"
              type="number"
              min="1"
              max="100"
              required /></label
          ><label
            >每码设备数<input
              v-model.number="draft.capacity"
              type="number"
              min="1"
              max="100"
              required /></label
          ><label
            >过期时间（北京时间）<input
              type="datetime-local"
              v-model="draft.expires"
              required
          /></label>
        </div>
        <button class="primary" :disabled="busy">生成</button>
      </form>
      <section v-if="codes.length" class="card">
        <p class="alert">完整兑换码只显示一次，离开页面前请导出。</p>
        <textarea
          readonly
          :value="codes.join('\n')"
          aria-label="兑换码"
        /><button
          @click="
            exportCsv('Kovela 兑换码', [['兑换码'], ...codes.map((c) => [c])])
          "
        >
          导出 CSV
        </button>
      </section>
      <section v-if="claims" class="card">
        <h2>{{ hint }} · 兑换记录</h2>
        <p v-if="!claims.length">尚未兑换</p>
        <p v-for="r in claims" :key="r.order_no">
          {{ stamp(r.at) }} · {{ mask(r.device) }} · {{ r.order_no }}
        </p>
      </section>
      <section class="card">
        <form class="row" @submit.prevent="run(() => load(0))">
          <input v-model.trim="search.query" placeholder="批次或尾号" /><button
            :disabled="busy"
          >
            查询
          </button>
        </form>
        <div class="table-wrap">
          <table>
            <thead>
              <tr>
                <th>批次 / 尾号</th>
                <th>应用</th>
                <th>已兑换</th>
                <th>有效期</th>
                <th>操作</th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="v in gifts.items" :key="v.id">
                <td>{{ v.batch }} / {{ v.hint }}</td>
                <td>
                  {{
                    gifts.products.find((p) => p.id === v.product)?.name ||
                    v.product
                  }}
                  {{ v.edition }}
                </td>
                <td>{{ v.used }} / {{ v.capacity }}</td>
                <td>{{ v.disabled ? "已作废" : stamp(v.expires) }}</td>
                <td>
                  <div class="row">
                    <button
                      :disabled="busy"
                      @click="
                        run(async () => {
                          claims = await call('redemptions', { id: v.id });
                          hint = v.hint;
                        })
                      "
                    >
                      记录</button
                    ><button
                      class="danger"
                      :disabled="busy || !!v.disabled || v.used >= v.capacity"
                      @click="disable(v)"
                    >
                      作废
                    </button>
                  </div>
                </td>
              </tr>
            </tbody>
          </table>
        </div>
        <p class="muted" v-if="!gifts.items.length">暂无兑换码</p>
      </section>
    </template>
    <template v-if="mode === 'notices'"
      ><div class="row">
        <button class="primary" :disabled="busy" @click="edit()">
          新增公告</button
        ><small>未指定版本时同步至官网和插件</small>
      </div>
      <form v-if="form" class="card" @submit.prevent="save">
        <div class="row">
          <label
            >标题<input
              v-model.trim="form.title"
              required
              maxlength="60" /></label
          ><label
            >分类<select v-model="form.category">
              <option
                v-for="c in ['通知', '游戏更新', '维护', '活动', '已知问题']"
                :key="c"
              >
                {{ c }}
              </option>
            </select></label
          >
        </div>
        <div class="row">
          <label
            >适用游戏<select v-model="form.product">
              <option value="">全局</option>
              <option
                v-for="p in products"
                :key="p.productId"
                :value="p.productId"
              >
                {{ p.productName }}
              </option>
            </select></label
          ><label
            >仅限插件版本<input
              v-model.trim="form.version"
              placeholder="例如 2.1.1，留空不限"
          /></label>
        </div>
        <div class="row">
          <label
            >上线（北京时间，留空立即）<input
              v-model="start"
              type="datetime-local"
              step="1" /></label
          ><label
            >下线（留空不限）<input
              v-model="end"
              type="datetime-local"
              step="1"
          /></label>
        </div>
        <label
          >正文 · 支持 Markdown **粗体** 与换行<textarea
            v-model="form.content"
            maxlength="800"
            required
          />
        </label>
        <div class="card">
          <h3>{{ form.category }} · {{ form.title || "公告预览" }}</h3>
          <NoticeText :content="form.content" />
        </div>
        <div class="row">
          <label class="check"
            ><input
              type="checkbox"
              v-model="form.enabled"
              :true-value="1"
              :false-value="0"
            />启用</label
          ><button class="primary" :disabled="busy">保存公告</button
          ><button type="button" @click="form = undefined">取消</button>
        </div>
      </form>
      <section class="card" v-for="n in notices" :key="n.id">
        <div class="row">
          <h2>{{ n.title }}</h2>
          <span class="badge">{{
            !n.enabled
              ? "停用"
              : n.starts > Date.now() / 1000
                ? "待发布"
                : n.ends && Date.now() / 1000 >= n.ends
                  ? "已过期"
                  : "已上线"
          }}</span
          ><button @click="edit(n)">编辑</button
          ><button class="danger" :disabled="busy" @click="remove(n.id)">
            删除
          </button>
        </div>
        <small
          >{{ n.category }} · {{ stamp(n.starts) }} 至 {{ stamp(n.ends) }} ·
          {{ n.product || "全局" }} {{ n.version }}</small
        ><NoticeText :content="n.content" />
      </section>
      <p class="muted" v-if="!notices?.length">暂无公告</p></template
    >
    <Pager
      :busy="busy"
      :page="page"
      :more="more"
      @turn="(n) => run(() => load(n))"
    />
  </div>
</template>
