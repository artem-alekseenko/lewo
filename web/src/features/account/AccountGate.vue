<script setup lang="ts">
/**
 * Memory-only account policy gate (T011) and interactive auth (T019).
 * Synchronizes after sign-in and mounts onboarding only after eligible policy
 * evidence (FR-011, AC-US1). Google/password registration, verification,
 * reset, logout, and ownership-first linking stay on the provider-neutral
 * session (FR-001, FM-007). Verified email is necessary but insufficient
 * (FR-002). Auth/policy state stays in memory: no IndexedDB, Web Storage,
 * or Cache API writes.
 */
import { computed, nextTick, onMounted, onUnmounted, ref, shallowRef } from "vue";
import { initializeFirebase } from "@/app/firebase_init";
import { FirebaseAuthSession } from "@/app/auth/firebase_auth_session";
import { FirebaseAuthTokenProvider } from "@/app/auth/firebase_auth_token_provider";
import {
  AuthFlowError,
  type AuthAction,
  type AuthSession,
  type SessionState,
} from "@/app/auth/auth_session";
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import {
  PolicyClient,
  isIsolatedDocumentBuild,
  safeDocumentHref,
  type PolicyAction,
  type PolicyState,
} from "./policy_client";

const props = defineProps<{
  session?: AuthSession;
  tokens?: AuthTokenProvider;
  client?: PolicyClient;
  fetch?: typeof fetch;
  origin?: string;
}>();

/**
 * `signOut` fires once, synchronously, when a signed-in person asks to sign
 * out (FR-004). A session lost for any other reason emits nothing.
 */
const emit = defineEmits<{ signOut: [] }>();

function injectedSignedInSession(): AuthSession {
  return {
    subscribe(listener: (value: SessionState) => void) {
      listener({ signedIn: true, emailVerified: false, pendingLink: false });
      return () => {};
    },
    async act(action: AuthAction) {
      if (action === "logout") {
        return;
      }
      throw new AuthFlowError("invalid");
    },
  };
}

const injectedAuth = props.tokens !== undefined;
const runtime = injectedAuth ? null : initializeFirebase();
const session =
  props.session ??
  (runtime === null
    ? injectedSignedInSession()
    : new FirebaseAuthSession(runtime.auth));
const tokens =
  props.tokens ?? new FirebaseAuthTokenProvider(runtime!.auth);
const client =
  props.client ?? new PolicyClient(tokens, props.fetch, props.origin);

const signedIn = ref<boolean | null>(null);
const registering = ref(false);
const busy = ref(false);
const authBusy = ref(false);
const pendingLink = ref(false);
const email = ref("");
const password = ref("");
const showPassword = ref(false);
const invalidEmail = ref(false);
const invalidPassword = ref(false);
const invalidLinkPassword = ref(false);
const terms = ref(false);
const privacy = ref(false);
const adult = ref(false);
const analytics = ref(false);
const marketing = ref(false);
const message = ref("");
const error = ref(false);
const state = shallowRef<PolicyState | null>(null);
const heading = ref<HTMLElement>();
const feedback = ref<HTMLElement>();

let generation = 0;
let accountEpoch: number | undefined;
let stop = () => {};
let focusedView = "";
let activeSyncEpoch: number | null = null;
let authInFlight = 0;
let syncDeadlineTimer: ReturnType<typeof setTimeout> | undefined;
const pendingOperationIds = new Map<string, string>();

/** Fail closed when a policy sync never settles, so retry is not stuck on a stall. */
const POLICY_SYNC_DEADLINE_MS = 15_000;

type GateView =
  | "loading"
  | "sign-in"
  | "register"
  | "prove-existing"
  | "confirm-link"
  | "account";

function gateView(): GateView {
  if (signedIn.value === null) {
    return "loading";
  }
  if (!signedIn.value && pendingLink.value) {
    return "prove-existing";
  }
  if (!signedIn.value && registering.value) {
    return "register";
  }
  if (!signedIn.value) {
    return "sign-in";
  }
  if (pendingLink.value) {
    return "confirm-link";
  }
  return "account";
}

const title = computed(() => {
  switch (gateView()) {
    case "prove-existing":
      return "Подтвердите существующий аккаунт";
    case "register":
      return "Создать аккаунт";
    case "sign-in":
      return "Войти в Lewo";
    case "confirm-link":
      return "Подтвердите привязку Google";
    case "loading":
    case "account":
      return "Ваш аккаунт";
  }
});

const creatingPassword = computed(
  () => registering.value && !pendingLink.value && !signedIn.value,
);

const passwordFieldId = computed(() =>
  creatingPassword.value ? "new-password" : "current-password",
);

const passwordName = computed(() =>
  creatingPassword.value ? "new-password" : "password",
);

function clearFieldErrors(): void {
  invalidEmail.value = false;
  invalidPassword.value = false;
  invalidLinkPassword.value = false;
}

function clearSecret(): void {
  password.value = "";
  showPassword.value = false;
}

function fieldDescribedBy(
  field: "email" | "password" | "linkPassword",
): string | undefined {
  const ids: string[] = [];
  if (
    (field === "email" || field === "password") &&
    gateView() === "prove-existing"
  ) {
    ids.push("account-link-proof");
  }
  const invalid =
    (field === "email" && invalidEmail.value) ||
    (field === "password" && invalidPassword.value) ||
    (field === "linkPassword" && invalidLinkPassword.value);
  if (invalid && message.value.length > 0) {
    ids.push("account-feedback");
  }
  return ids.length === 0 ? undefined : ids.join(" ");
}

function markInvalidFields(action: AuthAction): void {
  clearFieldErrors();
  if (action === "reset") {
    invalidEmail.value = true;
    return;
  }
  if (action === "linkPassword") {
    invalidLinkPassword.value = true;
    return;
  }
  if (action === "signIn" || action === "register") {
    invalidEmail.value = true;
    invalidPassword.value = true;
  }
}

function recoveryMessage(code: AuthFlowError["code"]): string {
  switch (code) {
    case "collision":
      return "Этот способ входа связан с существующим аккаунтом. Войдите паролем этого аккаунта, затем подтвердите привязку. Аккаунты не объединяются автоматически.";
    case "cancelled":
      return "Вход отменён. Можно повторить попытку.";
    case "link_failed":
      return "Этот способ входа уже используется. Привязка не выполнена. Войдите в аккаунт, которому он принадлежит, и подтвердите привязку явно.";
    case "retry":
      return "Действие временно недоступно. Повторите попытку позже.";
    case "invalid":
      return "Не удалось выполнить действие. Проверьте данные или повторите позже.";
  }
}

/**
 * Programmatic heading and error-summary focus must paint a visible ring.
 * `focus({ focusVisible: true })` matches `:focus-visible` in Chromium and
 * Firefox; unknown dictionary entries are ignored where the option is absent.
 */
function focusVisibly(element: HTMLElement | undefined): void {
  element?.focus({ focusVisible: true });
}

async function focusHeadingIfViewChanged(): Promise<void> {
  const next = gateView();
  if (next === focusedView) {
    return;
  }
  focusedView = next;
  await nextTick();
  focusVisibly(heading.value);
}

function documentHref(source: string): string | undefined {
  return safeDocumentHref(source);
}

function documentMarkerId(purpose: string): string {
  return `account-document-marker-${purpose}`;
}

function operationIdFor(key: string): string {
  const existing = pendingOperationIds.get(key);
  if (existing !== undefined) {
    return existing;
  }
  const created = crypto.randomUUID();
  pendingOperationIds.set(key, created);
  return created;
}

function clearPendingOperations(): void {
  pendingOperationIds.clear();
}

function noteAuthFlight(delta: 1 | -1): void {
  authInFlight += delta;
  authBusy.value = authInFlight > 0;
}

function clearSyncDeadline(): void {
  if (syncDeadlineTimer !== undefined) {
    clearTimeout(syncDeadlineTimer);
    syncDeadlineTimer = undefined;
  }
}

async function announce(text: string, isError = false): Promise<void> {
  message.value = text;
  error.value = isError;
  await nextTick();
  focusVisibly(feedback.value);
}

/** Checks access. A renewal keeps the screen and the unsaved optional choices. */
async function sync(epoch = generation, renewal = false): Promise<void> {
  activeSyncEpoch = epoch;
  busy.value = true;
  clearSyncDeadline();
  const request = client.request("sync");
  void request.catch(() => {});
  let rejectDeadline: (error: Error) => void = () => {};
  const deadline = new Promise<never>((_, reject) => {
    rejectDeadline = reject;
  });
  const timer = setTimeout(() => {
    if (syncDeadlineTimer === timer) {
      syncDeadlineTimer = undefined;
    }
    rejectDeadline(new Error("policy-sync-deadline"));
  }, POLICY_SYNC_DEADLINE_MS);
  syncDeadlineTimer = timer;
  try {
    const result = await Promise.race([request, deadline]);
    if (epoch !== generation) {
      return;
    }
    state.value = result;
    if (!renewal) {
      analytics.value = result.analytics;
      marketing.value = result.marketing;
    }
  } catch {
    if (epoch === generation) {
      state.value = null;
      await announce("Не удалось проверить доступ. Повторите попытку.", true);
    }
  } finally {
    clearTimeout(timer);
    if (syncDeadlineTimer === timer) {
      syncDeadlineTimer = undefined;
    }
    if (activeSyncEpoch === epoch) {
      activeSyncEpoch = null;
    }
    if (epoch === generation) {
      busy.value = false;
    }
  }
}

onMounted(() => {
  stop = session.subscribe((snapshot) => {
    const epoch = ++generation;
    // The provider renews the token about once an hour. The account and its access
    // are the same, so the mounted screen stays and access is checked behind it.
    const renewal =
      state.value?.state === "eligible" &&
      signedIn.value === true &&
      snapshot.signedIn &&
      !pendingLink.value &&
      !snapshot.pendingLink &&
      snapshot.accountEpoch !== undefined &&
      snapshot.accountEpoch === accountEpoch;
    accountEpoch = snapshot.accountEpoch;
    if (renewal) {
      void sync(epoch, true);
      return;
    }
    clearPendingOperations();
    state.value = null;
    const accountChanged =
      signedIn.value !== snapshot.signedIn ||
      pendingLink.value !== snapshot.pendingLink;
    signedIn.value = snapshot.signedIn;
    pendingLink.value = snapshot.pendingLink;
    if (snapshot.pendingLink && !snapshot.signedIn) {
      registering.value = false;
    }
    if (accountChanged) {
      clearFieldErrors();
      // The sign-in and link forms share one password ref. Hide it as soon
      // as logout or an account change leaves the view that collected it.
      clearSecret();
    }
    terms.value = false;
    privacy.value = false;
    adult.value = false;
    if (snapshot.signedIn) {
      void sync(epoch);
    } else if (authInFlight === 0) {
      // A superseded sync clears busy only for its own epoch. An automatic
      // sign-out starts no replacement sync, so release the gate here.
      activeSyncEpoch = null;
      clearSyncDeadline();
      busy.value = false;
    }
    void focusHeadingIfViewChanged();
  });
});

onUnmounted(() => {
  generation += 1;
  clearSyncDeadline();
  stop();
  clearPendingOperations();
  clearSecret();
  email.value = "";
  state.value = null;
});

function showRegistration(): void {
  if (pendingLink.value || busy.value) {
    return;
  }
  registering.value = !registering.value;
  clearSecret();
  clearFieldErrors();
  message.value = "";
  error.value = false;
  void focusHeadingIfViewChanged();
}

async function auth(action: AuthAction): Promise<void> {
  const viewAtStart = gateView();
  if (
    pendingLink.value &&
    !signedIn.value &&
    (action === "register" || action === "google")
  ) {
    registering.value = false;
    clearFieldErrors();
    await announce(
      "Сначала войдите паролем существующего аккаунта. Новый аккаунт не создаётся.",
      true,
    );
    return;
  }
  if (action === "reset" && email.value.trim().length === 0) {
    markInvalidFields("reset");
    await announce("Укажите email, затем повторите восстановление пароля.", true);
    return;
  }
  const proofCancel =
    action === "logout" && !signedIn.value && pendingLink.value;
  const submittedEmail = email.value;
  const submittedPassword = password.value;
  noteAuthFlight(1);
  busy.value = true;
  message.value = "";
  error.value = false;
  clearFieldErrors();
  let failed = false;
  if (action === "logout") {
    if (signedIn.value === true) {
      emit("signOut");
    }
    generation += 1;
    clearPendingOperations();
    clearSyncDeadline();
    state.value = null;
    signedIn.value = false;
    pendingLink.value = false;
    clearSecret();
  }
  try {
    await session.act(action, submittedEmail, submittedPassword);
    if (proofCancel) {
      await announce("Привязка отменена. Можно войти снова.");
    } else if (action === "logout") {
      await announce("Вы вышли из аккаунта.");
    } else if (action === "reset") {
      await announce("Если адрес подходит для восстановления, письмо отправлено.");
    } else if (action === "verify" || action === "register") {
      await announce("Проверьте почту, затем нажмите «Я подтвердил email».");
    } else if (
      action === "completeLink" ||
      action === "linkGoogle" ||
      action === "linkPassword"
    ) {
      await announce("Способ входа добавлен к этому аккаунту.");
    }
  } catch (caught) {
    failed = true;
    const code = caught instanceof AuthFlowError ? caught.code : "invalid";
    if (code === "invalid") {
      markInvalidFields(action);
    }
    await announce(recoveryMessage(code), true);
  } finally {
    noteAuthFlight(-1);
    clearSecret();
    if (activeSyncEpoch !== generation) {
      busy.value = false;
    }
  }
  // A successful view change announces through the status live region, then
  // returns focus to the new heading. Error summaries keep the focus taken
  // by announce() so the invalid fields stay associated with that summary.
  if (!failed && gateView() !== viewAtStart) {
    focusedView = viewAtStart;
    await focusHeadingIfViewChanged();
  }
}

async function policy(
  action: Exclude<PolicyAction, "sync">,
  purpose?: string,
): Promise<void> {
  const epoch = generation;
  const current = state.value;
  if (current === null) {
    return;
  }
  if (action === "accept" && !adult.value) {
    return;
  }
  busy.value = true;
  const key =
    action === "accept"
      ? `accept:${JSON.stringify(current.documents)}:${adult.value}`
      : action === "choices"
        ? `choices:${analytics.value}:${marketing.value}`
        : `withdraw:${purpose ?? ""}`;
  const operationId = operationIdFor(key);
  const body =
    action === "accept"
      ? {
          operationId,
          documents: current.documents.map(({ purpose: docPurpose, version, digest }) => ({
            purpose: docPurpose,
            version,
            digest,
          })),
          adultConfirmed: true as const,
        }
      : action === "choices"
        ? { operationId, analytics: analytics.value, marketing: marketing.value }
        : { operationId, purpose };
  if (action === "withdraw") {
    state.value = null;
  }
  try {
    const result = await client.request(action, body);
    pendingOperationIds.delete(key);
    if (epoch === generation) {
      state.value = result;
      analytics.value = result.analytics;
      marketing.value = result.marketing;
    }
  } catch {
    if (epoch === generation) {
      state.value = null;
      await announce("Изменение не подтверждено. Проверьте доступ повторно.", true);
    }
  } finally {
    if (epoch === generation) {
      busy.value = false;
    }
  }
}
</script>

<template>
  <section
    class="account-gate"
    lang="ru"
    aria-labelledby="account-title"
    :aria-busy="busy"
    :data-signed-in="signedIn?.toString()"
    :data-policy-state="signedIn === null ? undefined : (state?.state ?? (signedIn ? (busy ? 'checking' : 'unknown') : 'signed_out'))"
  >
    <h2 id="account-title" ref="heading" class="account-gate__title" tabindex="-1">
      {{ title }}
    </h2>
    <p
      v-if="message"
      id="account-feedback"
      ref="feedback"
      class="account-gate__feedback"
      tabindex="-1"
      :role="error ? 'alert' : 'status'"
    >
      {{ message }}
    </p>
    <p
      v-if="signedIn === null || (signedIn && busy && state === null)"
      class="account-gate__status"
      role="status"
    >
      Проверяем доступ.
    </p>
    <template v-if="signedIn === false">
      <p
        v-if="pendingLink"
        id="account-link-proof"
        class="account-gate__status"
      >
        Войдите паролем существующего аккаунта. Создание нового аккаунта и повторный вход через Google сейчас недоступны.
      </p>
      <form class="account-gate__form" @submit.prevent="auth(registering ? 'register' : 'signIn')">
        <label class="account-gate__label" for="account-email">Email</label>
        <input
          id="account-email"
          v-model="email"
          class="account-gate__control"
          name="email"
          type="email"
          autocomplete="username"
          :spellcheck="false"
          autocapitalize="none"
          required
          maxlength="254"
          enterkeyhint="next"
          :aria-invalid="invalidEmail ? 'true' : undefined"
          :aria-describedby="fieldDescribedBy('email')"
        >
        <label class="account-gate__label" :for="passwordFieldId">
          Пароль
        </label>
        <input
          :id="passwordFieldId"
          :key="passwordFieldId"
          v-model="password"
          class="account-gate__control"
          :name="passwordName"
          :type="showPassword ? 'text' : 'password'"
          :autocomplete="creatingPassword ? 'new-password' : 'current-password'"
          required
          maxlength="4096"
          enterkeyhint="done"
          :aria-invalid="invalidPassword ? 'true' : undefined"
          :aria-describedby="fieldDescribedBy('password')"
        >
        <button
          type="button"
          class="account-gate__button"
          @click="showPassword = !showPassword"
        >
          {{ showPassword ? "Скрыть пароль" : "Показать пароль" }}
        </button>
        <button type="submit" class="account-gate__button" :disabled="busy">
          {{
            pendingLink
              ? "Войти в существующий аккаунт"
              : registering
                ? "Создать аккаунт"
                : "Войти"
          }}
        </button>
      </form>
      <button
        v-if="!pendingLink"
        type="button"
        class="account-gate__button"
        :disabled="busy"
        @click="auth('google')"
      >
        Войти через Google
      </button>
      <button
        type="button"
        class="account-gate__button"
        :disabled="busy"
        @click="auth('reset')"
      >
        Восстановить пароль
      </button>
      <button
        v-if="pendingLink"
        type="button"
        class="account-gate__button"
        :disabled="busy"
        @click="auth('logout')"
      >
        Отменить привязку
      </button>
      <button
        v-if="!pendingLink"
        type="button"
        class="account-gate__button"
        :disabled="busy"
        @click="showRegistration"
      >
        {{ registering ? "Уже есть аккаунт" : "Регистрация" }}
      </button>
    </template>
    <template v-else-if="signedIn">
      <div v-if="pendingLink" class="account-gate__link">
        <p id="account-link-confirm" class="account-gate__status">
          Вход в существующий аккаунт выполнен. Привязка Google выполняется только этой кнопкой и не объединяет аккаунты.
        </p>
        <button
          type="button"
          class="account-gate__button"
          :disabled="busy"
          @click="auth('completeLink')"
        >
          Подтвердить привязку Google к этому аккаунту
        </button>
      </div>
      <button type="button" class="account-gate__button" :disabled="authBusy" @click="auth('logout')">
        Выйти
      </button>
      <button type="button" class="account-gate__button" :disabled="busy" @click="sync()">
        Проверить доступ
      </button>
      <template v-if="state !== null && !state.emailVerified">
        <p class="account-gate__status">Для доступа необходимо подтвердить email.</p>
        <button type="button" class="account-gate__button" :disabled="busy" @click="auth('verify')">
          Отправить письмо подтверждения повторно
        </button>
        <button type="button" class="account-gate__button" :disabled="busy" @click="auth('reload')">
          Я подтвердил email
        </button>
      </template>
      <p
        v-if="!busy && (state === null || state.state === 'policy_unavailable')"
        class="account-gate__status"
        role="status"
      >
        Доступ пока недоступен. Обязательные документы или условия доступа ещё не подтверждены.
      </p>
      <p
        v-if="state?.state === 'subscription_required'"
        class="account-gate__status"
        role="status"
      >
        Для доступа требуется активное разрешение владельца сервиса.
      </p>
      <form
        v-if="state?.documents.length === 2 && state.state !== 'eligible'"
        class="account-gate__form"
        @submit.prevent="policy('accept')"
      >
        <ul class="account-gate__documents">
          <li v-for="document in state.documents" :key="document.purpose">
            <template v-if="documentHref(document.source)">
              <a
                class="account-gate__document-link"
                :href="documentHref(document.source)"
                target="_blank"
                rel="noopener noreferrer"
                :aria-describedby="isIsolatedDocumentBuild() ? documentMarkerId(document.purpose) : undefined"
              >
                {{ document.purpose === "terms" ? "Условия использования" : "Уведомление о конфиденциальности" }}
                — {{ document.version }}
              </a>
              <p
                v-if="isIsolatedDocumentBuild()"
                :id="documentMarkerId(document.purpose)"
                class="account-gate__document-marker"
                lang="en"
              >
                Non-production test draft, not an approved production legal text.
              </p>
            </template>
            <span v-else class="account-gate__document-text">
              {{ document.purpose === "terms" ? "Условия использования" : "Уведомление о конфиденциальности" }}
              — {{ document.version }}
            </span>
          </li>
        </ul>
        <label class="account-gate__check" for="account-terms">
          <input id="account-terms" v-model="terms" type="checkbox" required>
          Я принимаю указанную версию Условий использования.
        </label>
        <label class="account-gate__check" for="account-privacy">
          <input id="account-privacy" v-model="privacy" type="checkbox" required>
          Я ознакомился с указанной версией Уведомления о конфиденциальности.
        </label>
        <label class="account-gate__check" for="account-adult">
          <input id="account-adult" v-model="adult" type="checkbox" required>
          Мне исполнилось 18 лет.
        </label>
        <button
          type="submit"
          class="account-gate__button"
          :disabled="busy || !state.emailVerified"
        >
          Подтвердить обязательные условия
        </button>
      </form>
      <form v-if="state" class="account-gate__form" @submit.prevent="policy('choices')">
        <fieldset class="account-gate__choices">
          <legend>Необязательные предпочтения</legend>
          <label class="account-gate__check" for="account-analytics">
            <input id="account-analytics" v-model="analytics" type="checkbox">
            Аналитика и необязательные cookies
          </label>
          <label class="account-gate__check" for="account-marketing">
            <input id="account-marketing" v-model="marketing" type="checkbox">
            Маркетинговые письма
          </label>
          <p class="account-gate__hint">
            Отказ не ограничивает доступ. Аналитика и рассылки сейчас не включены.
          </p>
        </fieldset>
        <button type="submit" class="account-gate__button" :disabled="busy">
          Сохранить предпочтения
        </button>
      </form>
      <details class="account-gate__details">
        <summary>Способы входа и обязательные условия</summary>
        <button
          v-if="!pendingLink"
          type="button"
          class="account-gate__button"
          :disabled="busy"
          @click="auth('linkGoogle')"
        >
          Привязать Google
        </button>
        <form
          v-if="!pendingLink"
          class="account-gate__form"
          @submit.prevent="auth('linkPassword')"
        >
          <label class="account-gate__label" for="new-password">
            Новый пароль для этого аккаунта
          </label>
          <input
            id="new-password"
            v-model="password"
            class="account-gate__control"
            name="new-password"
            :type="showPassword ? 'text' : 'password'"
            autocomplete="new-password"
            required
            maxlength="4096"
            enterkeyhint="done"
            :aria-invalid="invalidLinkPassword ? 'true' : undefined"
            :aria-describedby="fieldDescribedBy('linkPassword')"
          >
          <button
            type="button"
            class="account-gate__button"
            @click="showPassword = !showPassword"
          >
            {{ showPassword ? "Скрыть пароль" : "Показать пароль" }}
          </button>
          <button type="submit" class="account-gate__button" :disabled="busy">
            Добавить вход с паролем
          </button>
        </form>
        <button
          v-for="purpose in ['terms', 'privacy', 'adult']"
          :key="purpose"
          type="button"
          class="account-gate__button"
          :disabled="busy || !state"
          @click="policy('withdraw', purpose)"
        >
          Отозвать
          {{
            purpose === "terms"
              ? "принятие условий"
              : purpose === "privacy"
                ? "подтверждение ознакомления"
                : "подтверждение 18+"
          }}
        </button>
      </details>
      <slot v-if="state?.state === 'eligible'" :tokens="tokens" />
    </template>
  </section>
</template>

<style scoped>
.account-gate {
  --account-gate-color-text: oklch(0.25 0.03 260);
  --account-gate-color-error: oklch(0.38 0.14 25);
  --account-gate-color-focus: oklch(0.45 0.12 260);
  --account-gate-space: 1rem;
  --account-gate-gap: 0.75rem;
  --account-gate-control-min: 2.75rem;
  max-inline-size: 44rem;
  display: grid;
  gap: var(--account-gate-space);
  color: var(--account-gate-color-text);
}

.account-gate__title {
  margin-block: 0;
  font-size: 1.25rem;
  line-height: 1.3;
}

.account-gate__form,
.account-gate__choices,
.account-gate__link {
  display: grid;
  gap: var(--account-gate-gap);
}

.account-gate__control:not([type="checkbox"]) {
  min-block-size: var(--account-gate-control-min);
  font: inherit;
  padding-inline: 0.5rem;
}

.account-gate__button {
  min-block-size: var(--account-gate-control-min);
  font: inherit;
  padding-block: 0.5rem;
  padding-inline: 1rem;
  cursor: pointer;
}

.account-gate__label,
.account-gate__check,
.account-gate__status,
.account-gate__hint,
.account-gate__document-marker {
  line-height: 1.5;
}

.account-gate__document-marker {
  margin-block: 0;
  margin-inline: 0;
}

.account-gate__check {
  min-block-size: 1.5rem;
}

.account-gate__feedback:focus-visible,
.account-gate__title:focus-visible,
.account-gate__button:focus-visible,
.account-gate__control:focus-visible,
.account-gate__check:focus-within,
.account-gate__document-link:focus-visible {
  outline: 0.1875rem solid var(--account-gate-color-focus);
  outline-offset: 0.1875rem;
}

.account-gate__feedback[role="alert"] {
  color: var(--account-gate-color-error);
}
</style>
