import { mount } from 'svelte'
import './findbar.css'
import FindBar from './FindBar.svelte'
import { initI18nFromUrl } from './lib/i18n.svelte'

initI18nFromUrl()

const app = mount(FindBar, {
  target: document.getElementById('app')!,
})

export default app
