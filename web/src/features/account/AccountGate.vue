<script setup lang="ts">
import { ref, shallowRef, onMounted, onUnmounted, nextTick } from "vue";
import { initializeFirebase } from "@/app/firebase_init";
import { FirebaseAuthSession } from "@/app/auth/firebase_auth_session";
import { FirebaseAuthTokenProvider } from "@/app/auth/firebase_auth_token_provider";
import { AuthFlowError, type AuthSession, type AuthAction } from "@/app/auth/auth_session";
import type { AuthTokenProvider } from "@/app/auth/auth_token_provider";
import { PolicyClient, type PolicyState } from "./policy_client";

const props = defineProps<{ session?: AuthSession; tokens?: AuthTokenProvider; client?: PolicyClient }>();
const runtime = props.session && props.tokens ? null : initializeFirebase();
const session = props.session ?? new FirebaseAuthSession(runtime!.auth);
const tokens = props.tokens ?? new FirebaseAuthTokenProvider(runtime!.auth);
const client = props.client ?? new PolicyClient(tokens);
const signedIn=ref(false), registering=ref(false), busy=ref(false), pendingLink=ref(false);
const email=ref(""), password=ref(""), showPassword=ref(false), terms=ref(false), privacy=ref(false), adult=ref(false);
const analytics=ref(false), marketing=ref(false), message=ref(""), error=ref(false);
const state=shallowRef<PolicyState|null>(null), heading=ref<HTMLElement>(), feedback=ref<HTMLElement>();
let generation=0; let stop=()=>{};
async function announce(text:string,isError=false) { message.value=text;error.value=isError;await nextTick();feedback.value?.focus(); }
async function sync(epoch=generation) {
  try { const result=await client.request("sync");if(epoch!==generation)return;
    state.value=result; analytics.value=result.analytics;marketing.value=result.marketing;
  } catch {if(epoch===generation){state.value=null;await announce("Не удалось проверить доступ. Повторите попытку.",true);}}
}
onMounted(()=>{stop=session.subscribe(s=>{
  const epoch=++generation; state.value=null;signedIn.value=s.signedIn;pendingLink.value=s.pendingLink;
  terms.value=false;privacy.value=false;adult.value=false;
  if(s.signedIn)void sync(epoch);
  void nextTick(()=>heading.value?.focus());
});});
onUnmounted(()=>{++generation;stop();password.value="";email.value="";state.value=null;});
async function auth(action:AuthAction){
  busy.value=true;message.value="";
  if(action==="logout"){++generation;state.value=null;signedIn.value=false;}
  try {await session.act(action,email.value,password.value);
    if(action==="reset")await announce("Если адрес подходит для восстановления, письмо отправлено.");
    if(action==="verify" || action==="register")await announce("Проверьте почту, затем нажмите «Я подтвердил email».");
  }catch(e){
    const text=e instanceof AuthFlowError && e.code==="collision"
      ? "Войдите в существующий аккаунт, затем подтвердите привязку Google."
      : e instanceof AuthFlowError && e.code==="cancelled" ? "Вход отменён. Можно повторить попытку."
      : e instanceof AuthFlowError && e.code==="link_failed" ? "Способ входа уже используется. Войдите в связанный с ним аккаунт."
      : "Не удалось выполнить действие. Проверьте данные или повторите позже.";
    await announce(text,true);
  }finally{password.value="";busy.value=false;}
}
async function policy(action:"accept"|"choices"|"withdraw",purpose?:string){
  const epoch=generation, current=state.value;
  if(!current)return;
  busy.value=true;
  const operationId=crypto.randomUUID();
  const body=action==="accept" ? {operationId,documents:current.documents.map(({purpose,version,digest})=>({purpose,version,digest})),adultConfirmed:adult.value}
    : action==="choices" ? {operationId,analytics:analytics.value,marketing:marketing.value} : {operationId,purpose};
  if(action==="withdraw")state.value=null;
  try {const result=await client.request(action,body);if(epoch===generation)state.value=result;}
  catch {if(epoch===generation){state.value=null;await announce("Изменение не подтверждено. Проверьте доступ повторно.",true);}}
  finally{busy.value=false;}
}
</script>

<template>
  <section class="account" lang="ru" aria-labelledby="account-title" :aria-busy="busy">
    <h2 id="account-title" ref="heading" tabindex="-1">{{ signedIn ? 'Ваш аккаунт' : registering ? 'Создать аккаунт' : 'Войти в Lewo' }}</h2>
    <p v-if="message" ref="feedback" tabindex="-1" :role="error ? 'alert' : 'status'">{{ message }}</p>
    <template v-if="!signedIn">
      <form @submit.prevent="auth(registering ? 'register' : 'signIn')">
        <label for="account-email">Email</label>
        <input id="account-email" v-model="email" name="email" type="email" autocomplete="username" :spellcheck="false" required maxlength="254">
        <label :for="registering ? 'new-password' : 'current-password'">Пароль</label>
        <input :id="registering ? 'new-password' : 'current-password'" v-model="password" name="password" :type="showPassword ? 'text' : 'password'" :autocomplete="registering ? 'new-password' : 'current-password'" required maxlength="4096">
        <button type="button" :aria-pressed="showPassword" @click="showPassword=!showPassword">Показать пароль</button>
        <button type="submit" :disabled="busy">{{ registering ? 'Создать аккаунт' : 'Войти' }}</button>
      </form>
      <button type="button" :disabled="busy" @click="auth('google')">Войти через Google</button>
      <button type="button" :disabled="busy || !email" @click="auth('reset')">Восстановить пароль</button>
      <button type="button" @click="registering=!registering; password=''">{{ registering ? 'Уже есть аккаунт' : 'Регистрация' }}</button>
    </template>
    <template v-else>
      <button type="button" :disabled="busy" @click="auth('logout')">Выйти</button>
      <button type="button" :disabled="busy" @click="sync()">Проверить доступ</button>
      <template v-if="!state?.emailVerified">
        <p>Для доступа необходимо подтвердить email.</p>
        <button type="button" :disabled="busy" @click="auth('verify')">Отправить письмо подтверждения повторно</button>
        <button type="button" :disabled="busy" @click="auth('reload')">Я подтвердил email</button>
      </template>
      <p v-if="!state || state.state==='policy_unavailable'" role="status">Доступ пока недоступен. Обязательные документы или условия доступа ещё не подтверждены.</p>
      <p v-if="state?.state==='subscription_required'" role="status">Для доступа требуется активное разрешение владельца сервиса.</p>
      <form v-if="state?.documents.length===2 && state.state!=='eligible'" @submit.prevent="policy('accept')">
        <ul><li v-for="document in state.documents" :key="document.purpose"><a :href="document.source" target="_blank" rel="noopener noreferrer">{{ document.purpose==='terms' ? 'Условия использования' : 'Уведомление о конфиденциальности' }} — {{ document.version }}</a></li></ul>
        <label><input v-model="terms" type="checkbox" required> Я принимаю указанную версию Условий использования.</label>
        <label><input v-model="privacy" type="checkbox" required> Я ознакомился с указанной версией Уведомления о конфиденциальности.</label>
        <label><input v-model="adult" type="checkbox" required> Мне исполнилось 18 лет.</label>
        <button type="submit" :disabled="busy || !state.emailVerified">Подтвердить обязательные условия</button>
      </form>
      <form v-if="state" @submit.prevent="policy('choices')">
        <fieldset><legend>Необязательные предпочтения</legend>
          <label><input v-model="analytics" type="checkbox"> Аналитика и необязательные cookies</label>
          <label><input v-model="marketing" type="checkbox"> Маркетинговые письма</label>
          <p>Отказ не ограничивает доступ. Аналитика и рассылки сейчас не включены.</p>
        </fieldset>
        <button type="submit" :disabled="busy">Сохранить предпочтения</button>
      </form>
      <details><summary>Способы входа и обязательные условия</summary>
        <button v-if="pendingLink" type="button" :disabled="busy" @click="auth('completeLink')">Подтвердить привязку Google к этому аккаунту</button>
        <button type="button" :disabled="busy" @click="auth('linkGoogle')">Привязать Google</button>
        <form @submit.prevent="auth('linkPassword')">
          <label for="link-password">Новый пароль для этого аккаунта</label>
          <input id="link-password" v-model="password" type="password" autocomplete="new-password" required maxlength="4096">
          <button type="submit" :disabled="busy">Добавить вход с паролем</button>
        </form>
        <button v-for="purpose in ['terms','privacy','adult']" :key="purpose" type="button" :disabled="busy || !state" @click="policy('withdraw',purpose)">Отозвать {{ purpose==='terms' ? 'принятие условий' : purpose==='privacy' ? 'подтверждение ознакомления' : 'подтверждение 18+' }}</button>
      </details>
      <slot v-if="state?.state==='eligible'" :tokens="tokens" />
    </template>
  </section>
</template>

<style scoped>
.account { max-inline-size: 44rem; display: grid; gap: 1rem; }
form, fieldset { display: grid; gap: .75rem; }
input:not([type=checkbox]) { min-block-size: 2.75rem; font: inherit; padding-inline: .5rem; }
button { min-block-size: 2.75rem; font: inherit; padding: .5rem 1rem; cursor: pointer; }
label { line-height: 1.5; }
:focus-visible { outline: 3px solid #315ac9; outline-offset: 3px; }
[role=alert] { color: #9c2020; }
</style>
