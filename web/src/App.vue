<template>
  <div class="app">
    <main class="app__main">
      <h1 class="app__title">Lewo</h1>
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
