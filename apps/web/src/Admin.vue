<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, provide, ref } from "vue";
import type {
  OfflineLicense,
  OfflineRequest,
  PublicConfig,
} from "@kovela/protocol";
import { KovelaError } from "@kovela/client";
import { useContext } from "./context";
import RankAdmin from "./components/RankAdmin.vue";

import {
  Activity,
  ChartColumn,
  Database,
  ClipboardList,
  FileKey,
  Gift,
  History,
  KeyRound,
  LogOut,
  Mail,
  Megaphone,
  ScanSearch,
  Trophy,
  Users,
  Cloud,
  Wallet,
  Contact,
  Package,
  Webhook,
} from "lucide-vue-next";
import { consoleKey } from "./admin";
import Overview from "./components/ConsoleOverview.vue";
import Records from "./components/ConsoleRecords.vue";
import Delivery from "./components/ConsoleDelivery.vue";
import Operations from "./components/ConsoleOperations.vue";
import AfdianSync from "./components/AfdianSync.vue";
import D1Usage, { type D1UsageResult } from "./components/D1Usage.vue";
import Buyers from "./components/AfdianBuyers.vue";
import Plans from "./components/AfdianPlans.vue";
import AstroBoxRelay from "./components/AstroBoxRelay.vue";
import Revenue from "./components/AfdianRevenue.vue";

const pages = [
  { id: "overview", title: "数据概览", icon: ChartColumn, group: "工作台" },
  { id: "health", title: "服务监控", icon: Activity },
  { id: "d1", title: "D1 用量", icon: Database },
  { id: "sync", title: "账号与同步", icon: Cloud, group: "爱发电" },
  { id: "revenue", title: "收入分析", icon: Wallet },
  { id: "orders", title: "订单管理", icon: ClipboardList },
  { id: "buyers", title: "赞助者与买家", icon: Contact },
  { id: "plans", title: "商品与型号", icon: Package },
  { id: "delivery", title: "私信与补单", icon: Mail },
  { id: "relay", title: "AstroBox 转发", icon: Webhook },
  { id: "records", title: "授权与换机", icon: FileKey, group: "授权管理" },
  { id: "licenses", title: "许可证签发", icon: KeyRound },
  { id: "diagnosis", title: "激活诊断", icon: ScanSearch },
  { id: "vouchers", title: "兑换码", icon: Gift },
  { id: "rank", title: "排行榜管理", icon: Trophy, group: "运营与系统" },
  { id: "scores", title: "成绩与玩家", icon: Users },
  { id: "notices", title: "公告管理", icon: Megaphone },
  { id: "audit", title: "操作日志", icon: History },
];
const panel = ref("overview");
const title = computed(() => pages.find((p) => p.id === panel.value)?.title);
function navigate(id: string) {
  panel.value = id;
  error.value = "";
  window.scrollTo(0, 0);
}

const client = useContext().kovela;
const config = ref<PublicConfig>();
const keyInput = ref("");
const authenticatedKey = ref("");
const usageOnly = ref<D1UsageResult>();
const keyVisible = ref(false);
const authenticating = ref(false);
const issuing = ref(false);
const error = ref("");
const notice = ref("");
const requestText = ref("");
const orderNo = ref("");
const productId = ref("");
const deviceId = ref("");
const deviceModel = ref("");
const buyerConfirmed = ref(false);
const result = ref<OfflineLicense>();
const fileInput = ref<HTMLInputElement>();
const products = computed(() =>
  (config.value?.products ?? []).filter(
    (item) => item.available && item.productId !== "com.komoridev.watermelon",
  ),
);
const resultJson = computed(() =>
  result.value ? JSON.stringify(result.value, null, 2) : "",
);
let request = new AbortController();
provide(consoleKey, {
  get products() {
    return config.value?.products ?? [];
  },
  async call<T>(action: string, body: unknown = {}) {
    const { signal } = request;
    try {
      return await client.admin<T>(
        action,
        body,
        authenticatedKey.value,
        signal,
      );
    } catch (e) {
      if (!signal.aborted && e instanceof KovelaError && e.status === 401)
        logout();
      throw e;
    }
  },
});

function failure(cause: unknown) {
  if (request.signal.aborted) return;
  if (cause instanceof KovelaError && cause.status === 401) logout();
  error.value = cause instanceof Error ? cause.message : "请求失败。";
}
async function login(monitor = false) {
  if (authenticating.value) return;
  error.value = "";
  authenticating.value = true;
  try {
    const key = keyInput.value.trim();
    if (monitor) {
      usageOnly.value = await client.admin<D1UsageResult>("d1Usage", {}, key, request.signal);
      panel.value = "d1";
    } else {
      await client.authorizeAdmin(key, request.signal);
      config.value = await client.getConfig(request.signal);
      if (!productId.value && products.value[0])
        productId.value = products.value[0].productId;
    }
    authenticatedKey.value = key;
    keyInput.value = "";
    keyVisible.value = false;
  } catch (cause) {
    failure(cause);
  } finally {
    authenticating.value = false;
  }
}
function logout() {
  request.abort();
  request = new AbortController();
  config.value = undefined;
  usageOnly.value = undefined;
  productId.value = "";
  panel.value = "overview";
  authenticatedKey.value = "";
  keyInput.value = "";
  requestText.value = "";
  orderNo.value = "";
  deviceId.value = "";
  deviceModel.value = "";
  buyerConfirmed.value = false;
  result.value = undefined;
  error.value = "";
  notice.value = "";
}
function applyRequest(text: string) {
  if (text.length > 8192) throw new Error("申请内容过长。");
  let value: Partial<OfflineRequest>;
  try {
    value = JSON.parse(text);
  } catch {
    throw new Error("申请 JSON 格式不正确。");
  }
  if (
    !value ||
    value.v !== 1 ||
    value.type !== "kovela-offline-request" ||
    typeof value.orderNo !== "string" ||
    !/^\d{16,32}$/.test(value.orderNo) ||
    typeof value.productId !== "string" ||
    !products.value.some((item) => item.productId === value.productId) ||
    typeof value.deviceId !== "string" ||
    !/^[a-f0-9]{64}$/.test(value.deviceId) ||
    (value.deviceModel !== undefined &&
      (typeof value.deviceModel !== "string" ||
        [...value.deviceModel].length > 80 ||
        /[\u0000-\u001f\u007f]/.test(value.deviceModel)))
  )
    throw new Error("申请的订单、应用或设备码不正确。");
  orderNo.value = value.orderNo;
  productId.value = value.productId;
  deviceId.value = value.deviceId;
  deviceModel.value = value.deviceModel ?? "";
  buyerConfirmed.value = false;
  result.value = undefined;
}
function parseInput() {
  error.value = "";
  notice.value = "";
  try {
    applyRequest(requestText.value);
  } catch (cause) {
    failure(cause);
  }
}
async function selectFile(event: Event) {
  const target = event.target as HTMLInputElement;
  const file = target.files?.[0];
  if (!file) return;
  error.value = "";
  try {
    if (file.size > 8192) throw new Error("申请文件过长。");
    requestText.value = await file.text();
    applyRequest(requestText.value);
  } catch (cause) {
    failure(cause);
  } finally {
    target.value = "";
  }
}
function changed() {
  result.value = undefined;
  notice.value = "";
  buyerConfirmed.value = false;
}
async function issue() {
  if (issuing.value || !buyerConfirmed.value) return;
  error.value = "";
  notice.value = "";
  result.value = undefined;
  const input: OfflineRequest = {
    v: 1,
    type: "kovela-offline-request",
    orderNo: orderNo.value.trim(),
    productId: productId.value,
    deviceId: deviceId.value.trim(),
  };
  if (deviceModel.value) input.deviceModel = deviceModel.value;
  if (
    !/^\d{16,32}$/.test(input.orderNo) ||
    !/^[a-f0-9]{64}$/.test(input.deviceId)
  ) {
    error.value = "订单号须为 16~32 位数字，设备码须为 64 位小写十六进制字符。";
    return;
  }
  issuing.value = true;
  try {
    result.value = await client.issueOfflineLicense(
      input,
      authenticatedKey.value,
      request.signal,
    );
  } catch (cause) {
    failure(cause);
  } finally {
    issuing.value = false;
  }
}
async function copy(text: string) {
  error.value = "";
  try {
    await navigator.clipboard.writeText(text);
    notice.value = "已复制";
  } catch {
    error.value = "无法写入剪贴板，请选择内容复制或下载文件。";
  }
}
function download() {
  if (!result.value) return;
  const url = URL.createObjectURL(
    new Blob([resultJson.value + "\n"], { type: "application/json" }),
  );
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = `${orderNo.value}-${result.value.productId}-license.json`;
  anchor.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}
onMounted(() => {
  document.title = "Kovela | 管理后台";
});
onBeforeUnmount(() => request.abort());
</script>

<template>
  <div class="admin" :class="{ signed: authenticatedKey }">
    <aside class="rail">
      <a class="brand" href="/"
        ><img
          src="/brand/kovela-mark.png"
          width="32"
          height="32"
          alt=""
        />Kovela <small>Admin</small></a
      >
      <nav v-if="authenticatedKey && !usageOnly" aria-label="管理功能">
        <template v-for="p in pages" :key="p.id">
          <small v-if="p.group">{{ p.group }}</small>
          <button
            :aria-current="panel === p.id ? 'page' : undefined"
            :disabled="issuing"
            @click="navigate(p.id)"
          >
            <component :is="p.icon" :size="17" />{{ p.title }}
          </button>
        </template>
      </nav>
      <button v-if="authenticatedKey" class="exit" @click="logout">
        <LogOut :size="16" />退出登录
      </button>
    </aside>
    <main>
      <h1>{{ authenticatedKey ? title : "管理后台" }}</h1>
      <p v-if="error" class="alert" role="alert">{{ error }}</p>
      <form v-if="!authenticatedKey" class="gate card" @submit.prevent="login()">
        <div class="key">
          <label for="admin-key">管理员访问密钥</label>
          <input
            id="admin-key"
            v-model="keyInput"
            :type="keyVisible ? 'text' : 'password'"
            autocomplete="off"
            :disabled="authenticating"
            required
          />
          <button
            type="button"
            :aria-label="keyVisible ? '隐藏密钥' : '显示密钥'"
            @click="keyVisible = !keyVisible"
          >
            {{ keyVisible ? "隐藏" : "显示" }}
          </button>
        </div>
        <button
          type="submit"
          class="primary"
          :disabled="authenticating || !keyInput.trim()"
        >
          {{ authenticating ? "验证中" : "验证密钥" }}
        </button>
        <button type="button" :disabled="authenticating || !keyInput.trim()" @click="login(true)">
          <Database :size="16" />仅查看 D1 用量
        </button>
      </form>
      <KeepAlive v-else>
        <RankAdmin
          v-if="panel === 'rank'"
          :admin-key="authenticatedKey"
          @unauthorized="logout"
        />
      </KeepAlive>
      <template v-if="authenticatedKey">
        <D1Usage v-if="panel === 'd1'" :initial="usageOnly" />
        <AfdianSync v-if="panel === 'sync'" @usage="navigate('d1')" />
        <Revenue v-if="panel === 'revenue'" />
        <Buyers v-if="panel === 'buyers'" />
        <Plans v-if="panel === 'plans'" @sync="navigate('sync')" />
        <Overview
          v-if="['overview', 'health', 'audit'].includes(panel)"
          :key="panel"
          :mode="panel"
          @go="navigate"
        />
        <Records
          v-if="['orders', 'records', 'diagnosis'].includes(panel)"
          :key="panel"
          :mode="panel"
        />
        <Delivery v-if="panel === 'delivery'" />
        <AstroBoxRelay v-if="panel === 'relay'" />
        <Operations
          v-if="['vouchers', 'scores', 'notices'].includes(panel)"
          :key="panel"
          :mode="panel"
        />
      </template>
      <div v-if="authenticatedKey && panel === 'licenses'" class="admin-grid">
        <section class="card" aria-label="签发申请">
          <div class="row">
            <h2>激活申请</h2>
            <button
              type="button"
              :disabled="issuing"
              @click="fileInput?.click()"
            >
              选择文件
            </button>
            <input
              ref="fileInput"
              class="sr"
              type="file"
              accept=".json,.txt,application/json,text/plain"
              @change="selectFile"
            />
          </div>
          <label for="request-json"
            >申请 JSON
            <textarea
              id="request-json"
              v-model="requestText"
              :disabled="issuing"
              spellcheck="false"
              @change="parseInput"
            />
          </label>
          <button
            type="button"
            :disabled="issuing || !requestText.trim()"
            @click="parseInput"
          >
            读取申请
          </button>
          <form @submit.prevent="issue">
            <label for="order-number"
              >爱发电订单号
              <input
                id="order-number"
                v-model="orderNo"
                class="mono"
                inputmode="numeric"
                autocomplete="off"
                :disabled="issuing"
                required
                maxlength="32"
                @input="changed"
              />
            </label>
            <label for="product"
              >应用
              <select
                id="product"
                v-model="productId"
                :disabled="issuing"
                required
                @change="changed"
              >
                <option
                  v-for="item in products"
                  :key="item.productId"
                  :value="item.productId"
                >
                  {{ item.productName }}
                </option>
              </select>
            </label>
            <label for="device-code"
              >设备码
              <textarea
                id="device-code"
                v-model="deviceId"
                :disabled="issuing"
                required
                maxlength="64"
                spellcheck="false"
                @input="changed"
              />
            </label>
            <p v-if="deviceModel" class="muted">{{ deviceModel }}</p>
            <label class="check"
              ><input
                v-model="buyerConfirmed"
                type="checkbox"
                :disabled="issuing"
              />已确认申请者是该订单买家，且设备码无误</label
            >
            <button
              type="submit"
              class="primary"
              :disabled="
                issuing || !buyerConfirmed || !config?.verificationEnabled
              "
            >
              {{ issuing ? "核单并签发中" : "核单并签发" }}
            </button>
          </form>
        </section>
        <section class="card" aria-label="签发结果">
          <h2>签发结果</h2>
          <template v-if="result">
            <p class="ok">已签发 · {{ result.productName }}</p>
            <p class="muted">许可证编号</p>
            <p class="mono">{{ result.licenseId }}</p>
            <p class="muted">绑定设备</p>
            <p class="mono">{{ result.deviceId }}</p>
            <textarea :value="resultJson" readonly aria-label="许可证 JSON" />
            <div class="row">
              <button type="button" class="primary" @click="download">
                下载 JSON
              </button>
              <button type="button" @click="copy(resultJson)">复制 JSON</button>
              <button type="button" @click="copy(result.licenseToken)">
                复制授权串
              </button>
            </div>
            <p class="muted">订单设备绑定已登记。手环安装尚未确认。</p>
          </template>
          <p v-else class="muted">
            {{ issuing ? "正在核实订单与设备绑定…" : "尚未签发" }}
          </p>
          <p v-if="notice" class="ok" role="status">{{ notice }}</p>
        </section>
      </div>
    </main>
  </div>
</template>
