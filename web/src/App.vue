<script lang="ts" setup>
/**
 * Vue application shell (T190) composing the guided OnboardingView (T216).
 *
 * This root does not import a router, global state library, or any
 * service worker. Registration of a worker is deferred until that module
 * exists (plan Delivery, ADR-0006 hashed Vue assets).
 */
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import type { OnboardingController } from "@/features/onboarding/application/onboarding_controller";
import OnboardingView from "@/features/onboarding/interface/OnboardingView.vue";
import AccountGate from "@/features/account/AccountGate.vue";

defineProps<{
  controller?: OnboardingController;
  authTokenProvider?: AuthTokenProvider;
  fetch?: typeof fetch;
  origin?: string;
}>();
</script>

<template>
  <div class="app">
    <main class="app__main">
      <h1 class="app__title">Lewo</h1>
      <OnboardingView
        v-if="controller || authTokenProvider"
        :controller="controller"
        :auth-token-provider="authTokenProvider"
        :fetch="fetch"
        :origin="origin"
      />
      <AccountGate v-else v-slot="{ tokens }">
        <OnboardingView :auth-token-provider="tokens" />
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
