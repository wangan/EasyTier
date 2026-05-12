// One-click-import composable.
//
// Bundles the deep-link / pasted-URL flow that drives
// `<OneClickImportDialog>`: lifecycle state, the join-callback that
// patches `editingMode`'s `config_server_url`, and the OS-level
// `easytier-deep-link` event listener.
//
// Lives in its own composable so that the main `pages/index.vue`
// (which upstream owns and ships) gains a single setup-time call
// rather than 40+ inline lines.

import { onMounted, ref, type Ref } from 'vue'
import type { Mode, WebClientConfig } from '~/composables/mode'

export interface OneClickImportHandle {
  visible: Ref<boolean>
  initial: Ref<string>
  open: (initial?: string) => void
  onApplyJoin: (configServerUrl: string) => void
}

/**
 * @param editingMode  ref to the mode currently being edited in the config-server dialog.
 * @param currentMode  ref to the active mode (used as fallback when no dialog is open).
 * @param showConfigServerDialog  setter for opening the config-server dialog.
 */
export function useOneClickImport(
  editingMode: Ref<Mode>,
  currentMode: Ref<Mode>,
  showConfigServerDialog: () => void,
): OneClickImportHandle {
  const visible = ref(false)
  const initial = ref<string>('')

  function open(initial_?: string) {
    initial.value = initial_ ?? ''
    visible.value = true
  }

  function onApplyJoin(configServerUrl: string) {
    if (
      (editingMode.value as WebClientConfig).config_server_url !== undefined ||
      editingMode.value.mode === 'normal'
    ) {
      ;(editingMode.value as WebClientConfig).config_server_url = configServerUrl
      showConfigServerDialog()
    }
    else {
      ;(currentMode.value as WebClientConfig).config_server_url = configServerUrl
    }
  }

  // Listen for OS-level `easytier://` deep links (dispatched from main.ts).
  // Also drain any URL queued before this page mounted.
  onMounted(() => {
    if (typeof window === 'undefined') return
    window.addEventListener('easytier-deep-link', ((ev: Event) => {
      const url = (ev as CustomEvent).detail as string
      open(url)
    }) as EventListener)
    const queued = sessionStorage.getItem('pending_easytier_url')
    if (queued) {
      sessionStorage.removeItem('pending_easytier_url')
      open(queued)
    }
  })

  return { visible, initial, open, onApplyJoin }
}
