<script setup lang="ts">
/**
 * Memory-only account policy gate (T011). Synchronizes after sign-in and mounts
 * onboarding only after eligible policy evidence (FR-011, AC-US1). Auth/policy
 * state stays in memory: no IndexedDB, Web Storage, or Cache API writes.
 */
import { nextTick, onMounted, onUnmounted, ref, shallowRef } from "vue";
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

const signedIn = ref(injectedAuth);
const registering = ref(false);
const busy = ref(injectedAuth);
const pendingLink = ref(false);
const email = ref("");
const password = ref("");
const showPassword = ref(false);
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
let stop = () => {};
const pendingOperationIds = new Map<string, string>();

function documentHref(source: string): string | undefined {
  return safeDocumentHref(source);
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

async function announce(text: string, isError = false): Promise<void> {
  message.value = text;
  error.value = isError;
  await nextTick();
  feedback.value?.focus();
}

async function sync(epoch = generation): Promise<void> {
  busy.value = true;
  try {
    const result = await client.request("sync");
    if (epoch !== generation) {
      return;
    }
    state.value = result;
    analytics.value = result.analytics;
    marketing.value = result.marketing;
  } catch {
    if (epoch === generation) {
      state.value = null;
      await announce("Не удалось проверить доступ. Повторите попытку.", true);
    }
  } finally {
    if (epoch === generation) {
      busy.value = false;
    }
  }
}

onMounted(() => {
  stop = session.subscribe((snapshot) => {
    const epoch = ++generation;
    clearPendingOperations();
    state.value = null;
    signedIn.value = snapshot.signedIn;
    pendingLink.value = snapshot.pendingLink;
    terms.value = false;
    privacy.value = false;
    adult.value = false;
    if (snapshot.signedIn) {
      void sync(epoch);
    }
    void nextTick(() => heading.value?.focus());
  });
});

onUnmounted(() => {
  generation += 1;
  stop();
  clearPendingOperations();
  password.value = "";
  email.value = "";
  state.value = null;
});

async function auth(action: AuthAction): Promise<void> {
  busy.value = true;
  message.value = "";
  if (action === "logout") {
    generation += 1;
    clearPendingOperations();
    state.value = null;
    signedIn.value = false;
  }
  try {
    await session.act(action, email.value, password.value);
    if (action === "reset") {
      await announce("Если адрес подходит для восстановления, письмо отправлено.");
    }
    if (action === "verify" || action === "register") {
      await announce("Проверьте почту, затем нажмите «Я подтвердил email».");
    }
  } catch (caught) {
    const text =
      caught instanceof AuthFlowError && caught.code === "collision"
        ? "Войдите в существующий аккаунт, затем подтвердите привязку Google."
        : caught instanceof AuthFlowError && caught.code === "cancelled"
          ? "Вход отменён. Можно повторить попытку."
          : caught instanceof AuthFlowError && caught.code === "link_failed"
            ? "Способ входа уже используется. Войдите в связанный с ним аккаунт."
            : "Не удалось выполнить действие. Проверьте данные или повторите позже.";
    await announce(text, true);
  } finally {
    password.value = "";
    busy.value = false;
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
    :data-signed-in="signedIn ? 'true' : 'false'"
    :data-policy-state="state?.state ?? (signedIn ? (busy ? 'checking' : 'unknown') : 'signed_out')"
  >
    <h2 id="account-title" ref="heading" class="account-gate__title" tabindex="-1">
      {{ signedIn ? "Ваш аккаунт" : registering ? "Создать аккаунт" : "Войти в Lewo" }}
    </h2>
    <p
      v-if="message"
      ref="feedback"
      class="account-gate__feedback"
      tabindex="-1"
      :role="error ? 'alert' : 'status'"
    >
      {{ message }}
    </p>
    <template v-if="!signedIn">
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
        >
        <label class="account-gate__label" :for="registering ? 'new-password' : 'current-password'">
          Пароль
        </label>
        <input
          :id="registering ? 'new-password' : 'current-password'"
          v-model="password"
          class="account-gate__control"
          name="password"
          :type="showPassword ? 'text' : 'password'"
          :autocomplete="registering ? 'new-password' : 'current-password'"
          required
          maxlength="4096"
          enterkeyhint="done"
        >
        <button
          type="button"
          class="account-gate__button"
          :aria-pressed="showPassword"
          @click="showPassword = !showPassword"
        >
          Показать пароль
        </button>
        <button type="submit" class="account-gate__button" :disabled="busy">
          {{ registering ? "Создать аккаунт" : "Войти" }}
        </button>
      </form>
      <button type="button" class="account-gate__button" :disabled="busy" @click="auth('google')">
        Войти через Google
      </button>
      <button
        type="button"
        class="account-gate__button"
        :disabled="busy || !email"
        @click="auth('reset')"
      >
        Восстановить пароль
      </button>
      <button
        type="button"
        class="account-gate__button"
        @click="registering = !registering; password = ''"
      >
        {{ registering ? "Уже есть аккаунт" : "Регистрация" }}
      </button>
    </template>
    <template v-else>
      <button type="button" class="account-gate__button" :disabled="busy" @click="auth('logout')">
        Выйти
      </button>
      <button type="button" class="account-gate__button" :disabled="busy" @click="sync()">
        Проверить доступ
      </button>
      <p v-if="busy && state === null" class="account-gate__status" role="status">
        Проверяем доступ.
      </p>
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
            <a
              v-if="documentHref(document.source)"
              class="account-gate__document-link"
              :href="documentHref(document.source)"
              target="_blank"
              rel="noopener noreferrer"
            >
              {{ document.purpose === "terms" ? "Условия использования" : "Уведомление о конфиденциальности" }}
              — {{ document.version }}
            </a>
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
          v-if="pendingLink"
          type="button"
          class="account-gate__button"
          :disabled="busy"
          @click="auth('completeLink')"
        >
          Подтвердить привязку Google к этому аккаунту
        </button>
        <button
          type="button"
          class="account-gate__button"
          :disabled="busy"
          @click="auth('linkGoogle')"
        >
          Привязать Google
        </button>
        <form class="account-gate__form" @submit.prevent="auth('linkPassword')">
          <label class="account-gate__label" for="link-password">
            Новый пароль для этого аккаунта
          </label>
          <input
            id="link-password"
            v-model="password"
            class="account-gate__control"
            type="password"
            autocomplete="new-password"
            required
            maxlength="4096"
          >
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
.account-gate__choices {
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
.account-gate__hint {
  line-height: 1.5;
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
