import Aura from '@primeuix/themes/aura';
import PrimeVue from 'primevue/config';

import EasyTierFrontendLib, { I18nUtils } from 'easytier-frontend-lib';
import { createRouter, createWebHistory } from 'vue-router/auto';
import { routes } from 'vue-router/auto-routes';
import App from '~/App.vue';
import { parseEasytierUrl } from '~/composables/deep_link';

import 'easytier-frontend-lib/style.css';
import { ConfirmationService, DialogService, ToastService } from 'primevue';
import '~/styles.css';


if (import.meta.env.PROD) {
  document.addEventListener('keydown', (event) => {
    if (
      event.key === 'F5'
      || (event.ctrlKey && event.key === 'r')
      || (event.metaKey && event.key === 'r')
    ) {
      event.preventDefault()
    }
  })

  document.addEventListener('contextmenu', (event) => {
    event.preventDefault()
  })
}

async function main() {
  await I18nUtils.loadLanguageAsync(localStorage.getItem('lang') || 'en')

  const app = createApp(App)

  const router = createRouter({
    history: createWebHistory(),
    routes,
  })

  app.use(router)
  app.use(createPinia())
  app.use(EasyTierFrontendLib)
  // app.use(i18n, { useScope: 'global' })
  app.use(PrimeVue, {
    theme: {
      preset: Aura,
      options: {
        prefix: 'p',
        darkModeSelector: 'system',
        cssLayer: {
          name: 'primevue',
          order: 'tailwind-base, primevue, tailwind-utilities',
        },
      },
    },
  })
  app.use(ToastService)
  app.use(DialogService)
  app.use(ConfirmationService)
  app.mount('#app')

  // Subscribe to deep-link events. When the OS hands us an
  // `easytier://bind-admin?...` URL, route to the admin page and pre-fill it
  // via sessionStorage. `easytier://join?...` pops the one-click import
  // dialog on the home page via the same channel.
  try {
    const { onOpenUrl, getCurrent } = await import('@tauri-apps/plugin-deep-link')
    const dispatch = (urls: string[] | null) => {
      if (!urls?.length) return
      const parsed = parseEasytierUrl(urls[0])
      if (!parsed) return
      sessionStorage.setItem('pending_easytier_url', urls[0])
      if (parsed.kind === 'bind-admin') {
        router.push('/admin').catch(() => { /* ignore */ })
      }
      else {
        // Stay on the current page; the home page watches sessionStorage.
        window.dispatchEvent(new CustomEvent('easytier-deep-link', { detail: urls[0] }))
      }
    }
    const initial = await getCurrent().catch(() => null)
    dispatch(initial as string[] | null)
    await onOpenUrl((urls) => dispatch(urls))
  }
  catch {
    // Deep-link plugin may be unavailable in some environments (e.g. first
    // frontend-only dev without the Tauri backend). Fail silent.
  }
}

main()
