import { mount } from 'svelte'
import './bookmarks.css'
import Bookmarks from './Bookmarks.svelte'
import { initI18nFromUrl } from './lib/i18n.svelte'

initI18nFromUrl()

const app = mount(Bookmarks, {
  target: document.getElementById('app')!,
})

export default app
