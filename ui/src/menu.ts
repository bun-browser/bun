import { mount } from 'svelte'
import './menu.css'
import Menu from './Menu.svelte'
import { initI18nFromUrl } from './lib/i18n.svelte'

initI18nFromUrl()

const app = mount(Menu, {
  target: document.getElementById('app')!,
})

export default app
