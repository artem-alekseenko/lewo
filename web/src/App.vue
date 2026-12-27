<script lang="ts" setup>
/**
 * Vue application shell (T190) composing the guided OnboardingView (T216).
 * T011 mounts OnboardingView only through AccountGate after eligible policy
 * synchronization (FR-011, AC-US1), including injected-controller test
 * composition. There is no App-level bypass around the gate.
 * T043 wraps onboarding in VocabularyGate: onboarding renders first and the
 * vocabulary view replaces it only after completed onboarding while the
 * vocabulary API is available (018 research R9, R10).
 *
 * This root does not import a router, global state library, or any
 * service worker. Registration of a worker is deferred until that module
 * exists (plan Delivery, ADR-0006 hashed Vue assets).
 *
 * A sign-out by the person deletes every vocabulary queue (FR-004). The
 * sign-out neither waits for nor depends on that deletion. AccountGate and the
 * vocabulary feature do not import each other; this shell connects them.
 */
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import type { OnboardingController } from "@/features/onboarding/application/onboarding_controller";
import OnboardingView from "@/features/onboarding/interface/OnboardingView.vue";
import AccountGate from "@/features/account/AccountGate.vue";
import VocabularyGate from "@/features/vocabulary/interface/VocabularyGate.vue";
import {
  deleteVocabularyQueues,
  type VocabularyQueuePersistence,
} from "@/features/vocabulary/application/save_entry";

const props = defineProps<{
  controller?: OnboardingController;
  authTokenProvider?: AuthTokenProvider;
  fetch?: typeof fetch;
  origin?: string;
  /** Vocabulary queue storage; production uses IndexedDB. */
  vocabularyPersistence?: VocabularyQueuePersistence;
}>();

function onSignOut(): void {
  void deleteVocabularyQueues(props.vocabularyPersistence).catch(() => undefined);
}
</script>

<template>
  <div class="app">
    <main class="app__main">
      <h1 class="app__title">Lewo</h1>
      <AccountGate
        :tokens="props.authTokenProvider"
        :fetch="props.fetch"
        :origin="props.origin"
        v-slot="{ tokens }"
        @sign-out="onSignOut"
      >
        <VocabularyGate
          :tokens="tokens"
          :fetch="props.fetch"
          :origin="props.origin"
          :persistence="props.vocabularyPersistence"
          v-slot="{ recheck }"
        >
          <OnboardingView
            :controller="props.controller"
            :auth-token-provider="tokens"
            :fetch="props.fetch"
            :origin="props.origin"
            @completed="recheck"
          />
        </VocabularyGate>
      </AccountGate>
    </main>
  </div>
</template>

<style scoped>
.app {
  box-sizing: border-box;
  min-block-size: 100dvh;
  margin: 0;
  color: oklch(0.25 0.03 260);
  background-color: oklch(0.99 0.01 260);
  font-family: system-ui, sans-serif;
}

.app__main {
  display: flex;
  flex-direction: column;
  gap: 1.5rem;
  padding-block: 1.5rem;
  padding-inline: 1.5rem;
}

.app__title {
  margin-block: 0;
  font-size: 1.5rem;
  line-height: 1.3;
  font-weight: 600;
}
</style>
