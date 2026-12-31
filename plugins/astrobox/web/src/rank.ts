import { computed, onMounted, ref, shallowReactive, shallowRef, watch } from "vue";
import { usePlugin } from "./bridge";

export interface Person {
  name: string;
  avatar: string | null;
  badge: number | null;
}

export interface RankSnapshot {
  settings: {
    server: string;
    officialServer: string;
    local: boolean;
    devGames: string[];
    consent: boolean;
    shareAvatar: boolean;
    hidden: boolean;
  };
  profile: (Person & {
    playerPrefix: string | null;
    canManage: boolean;
    paired: boolean;
    pairingCode: { code: string; expiresAt: number } | null;
    hasAvatar: boolean;
    canManageBadge: boolean;
    badgeLinked: boolean;
    badgeHidden: boolean;
    afdianStatus: "linked" | "unlinked" | "unavailable";
  }) | null;
  consentAskedBy: string | null;
  devices: string[];
  activity: string[];
  message: string;
  tone: "info" | "success" | "error";
  busy: boolean;
  refreshing: boolean;
  loadingBoard: boolean;
  storageError: string;
  games: {
    id: string;
    name: string;
    boards: { id: string; name: string; periods: string[] }[];
  }[];
  selectedGame: string | null;
  selectedBoard: string | null;
  period: string;
  deviceModel: string;
  deviceModels: string[];
  boardError: string;
  board: {
    name: string;
    total: number;
    me: { rank: number; score: string } | null;
    entries: (Person & { rank: number; score: string; deviceModel: string; me: boolean })[];
  } | null;
}

type Badges = Record<string, { label: string; source: string }>;
export const badges = shallowRef<Badges>();
export const portraits = shallowReactive(new Map<string, string>());
const submitting = ref(false);
let loadingBadges = false;
let loadingPortraits = false;
let wanted = new Set<string>();

async function loadBadges() {
  if (loadingBadges || badges.value) return;
  loadingBadges = true;
  try {
    badges.value = await usePlugin().query("rank.badges") as Badges | undefined;
  } finally {
    loadingBadges = false;
  }
}

// Keep just this board and profile. As the backend downloads thumbnails, merge
// the next set into the same serial queue rather than restarting the first batch.
async function loadPortraits(keys: Set<string>) {
  const { query } = usePlugin();
  wanted = keys;
  for (const key of portraits.keys()) if (!wanted.has(key)) portraits.delete(key);
  if (loadingPortraits) return;
  loadingPortraits = true;
  try {
    let current: Set<string>;
    do {
      current = wanted;
      const missing = Array.from(current).filter(key => !portraits.has(key));
      for (let i = 0; i < missing.length && current === wanted; i += 12) {
        const hashes = missing.slice(i, i + 12);
        const urls = await query("rank.avatars", { hashes }) as Record<string, string> | undefined;
        if (!urls) return;
        for (const key of hashes) {
          if (wanted.has(key) && urls[key]?.startsWith("data:image/")) portraits.set(key, urls[key]);
        }
      }
    } while (current !== wanted);
  } finally {
    loadingPortraits = false;
  }
}

export function useRank(page: "rank" | "profile") {
  const { state, route, run, navigate } = usePlugin();
  const rank = computed(() => state.value!.rank);
  const settings = computed(() => rank.value.settings);
  const profile = computed(() => rank.value.profile);
  const loading = computed(() => rank.value.refreshing || rank.value.loadingBoard);
  const busy = computed(() => submitting.value || rank.value.busy || loading.value);
  const locked = computed(() => busy.value || !!rank.value.storageError);

  async function send(method: string, payload?: unknown) {
    if (locked.value) return;
    submitting.value = true;
    try {
      await run(method, payload);
    } finally {
      submitting.value = false;
    }
  }

  const refresh = () => send("rank.refresh");
  const consent = (shareAvatar: boolean) => send("rank.consent", { shareAvatar });
  onMounted(() => {
    void loadBadges();
    if (page === "rank" || (settings.value.consent && !profile.value?.playerPrefix)) {
      if (!rank.value.storageError) void run("rank.refresh");
    }
  });

  const keys = computed(() => {
    const ids = new Set<string>();
    if (profile.value?.avatar) ids.add(profile.value.avatar);
    if (rank.value.board) {
      for (const entry of rank.value.board.entries) {
        if (entry.avatar && (page === "rank" || portraits.has(entry.avatar))) ids.add(entry.avatar);
      }
    }
    return ids;
  });
  watch(
    () => route.value === page ? Array.from(keys.value).sort().join(",") : null,
    value => {
      if (value !== null) void loadPortraits(keys.value);
    },
    { immediate: true },
  );

  return { rank, profile, settings, busy, locked, loading, refresh, consent, send, navigate };
}
