import { mount } from 'svelte'
import './bookmarks.css'
import Bookmarks from './Bookmarks.svelte'

const app = mount(Bookmarks, {
  target: document.getElementById('app')!,
})

export default app
