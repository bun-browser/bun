import { mount } from 'svelte'
import './findbar.css'
import FindBar from './FindBar.svelte'

const app = mount(FindBar, {
  target: document.getElementById('app')!,
})

export default app
