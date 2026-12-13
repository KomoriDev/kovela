<script setup lang="ts">
import { ref } from "vue";
import type { OfflineLicense } from "@kovela/protocol";
const code = ref(""),
  deviceId = ref(""),
  busy = ref(false),
  error = ref(""),
  result = ref<OfflineLicense>(),
  copied = ref(false);
async function redeem() {
  if (
    busy.value ||
    !confirm("确认设备码属于目标手环？成功后兑换名额将绑定该设备。")
  )
    return;
  busy.value = true;
  error.value = "";
  result.value = undefined;
  copied.value = false;
  try {
    const res = await fetch("/api/redeem", {
      method: "POST",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ code: code.value, deviceId: deviceId.value }),
      redirect: "error",
    });
    const value = await res.json();
    if (!res.ok) throw new Error(value.error.message);
    result.value = value;
  } catch (e) {
    error.value = e instanceof Error ? e.message : "兑换失败";
  } finally {
    busy.value = false;
  }
}
function download() {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(
    new Blob([JSON.stringify(result.value)], { type: "application/json" }),
  );
  link.download = "kovela-license.json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}
async function copy() {
  try {
    await navigator.clipboard.writeText(result.value!.licenseToken);
    copied.value = true;
  } catch {
    error.value = "请手动选择并复制授权串。";
  }
}
</script>
<template>
  <section class="shell redeem">
    <p class="eyebrow">Kovela</p>
    <h1>兑换授权</h1>
    <p>
      在 AstroBox 的 Kovela
      插件中进入离线激活，订单号留空。选择对应游戏并读取设备码，点「复制设备码」。请核对设备，兑换后不能自行更换。
    </p>
    <form @submit.prevent="redeem" @input="result = undefined">
      <label
        >兑换码<input
          v-model.trim="code"
          required
          maxlength="60"
          autocomplete="off"
          placeholder="KV-…"
          :disabled="busy" /></label
      ><label
        >设备码<input
          v-model.trim="deviceId"
          pattern="[a-f0-9]{64}"
          required
          maxlength="64"
          placeholder="64 位设备码"
          :disabled="busy" /></label
      ><button :disabled="busy">{{ busy ? "兑换中…" : "确认兑换" }}</button>
    </form>
    <p v-if="error" role="alert">{{ error }}</p>
    <template v-if="result"
      ><h2>{{ result.productName }} · 已签发</h2>
      <p>回到离线激活，粘贴授权串并写入手环。</p>
      <textarea
        :value="result.licenseToken"
        readonly
        aria-label="授权串"
      /><button @click="copy">{{ copied ? "已复制" : "复制授权串" }}</button>
      <button @click="download">下载许可证 JSON</button></template
    >
  </section>
</template>
<style scoped>
.redeem {
  max-width: 620px;
  padding: 150px 0 90px;
  line-height: 1.8;
}
.redeem h1 {
  font-size: 38px;
  margin: 10px 0;
}
.redeem form,
.redeem label {
  display: grid;
  gap: 10px;
  min-width: 0;
}
.redeem form {
  gap: 18px;
}
.redeem input,
.redeem textarea {
  width: 100%;
  padding: 14px;
  border-radius: 12px;
  background: #fff;
  border: 1px solid #0002;
}
.redeem button {
  background: #143c32;
  color: white;
  border: 0;
  border-radius: 12px;
  padding: 12px 20px;
}
.redeem [role="alert"] {
  color: #ac3424;
}
</style>
