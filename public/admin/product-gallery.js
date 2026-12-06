'use strict'

function productGallery(product, submit) {
  const paths = product.images ?? (product.image ? [product.image] : [])
  const photos = paths.map(url => ({ url, name: '' }))
  const list = el('ol', { class: 'product-gallery-list', 'aria-label': 'Pořadí fotografií' })
  const emptyList = el('p', { class: 'hint' }, 'Produkt zatím nemá fotografii.')
  const status = el('p', { class: 'hint', role: 'status' })
  const errors = el('ul', { class: 'error', role: 'alert', hidden: true })
  const upload = el('input', { type: 'file', multiple: true, accept: 'image/jpeg,image/png,image/webp', 'aria-describedby': 'gallery-upload-hint' })
  const coverField = field('Obrázek', 'image', paths[0] || '', { maxlength: 500, placeholder: '/images/produkt.webp' })
  const cover = coverField.querySelector('input')
  const coverOptions = el('details', {}, el('summary', {}, 'Zadat místní cestu k hlavní fotografii'), coverField)
  const editor = el('fieldset', { class: 'field full product-gallery' }, el('legend', {}, 'Fotografie produktu'),
    el('label', {}, el('span', {}, 'Nahrát fotografii'), upload),
    el('p', { class: 'hint', id: 'gallery-upload-hint' }, 'Můžete vybrat více souborů najednou. ', imageUploadHint),
    el('p', { class: 'hint' }, 'První fotografie se zobrazí v nabídce. Pořadí změňte přetažením nebo šipkami.'),
    emptyList, list, status, errors, coverOptions)
  let dragged = null

  function move(from, to, focusAction) {
    if (editor.disabled || from === to || to < 0 || to >= photos.length) return
    const [photo] = photos.splice(from, 1)
    photos.splice(to, 0, photo)
    render()
    if (focusAction) {
      const row = list.children[to]
      const next = row.querySelector(`[data-move="${focusAction}"]:enabled`) || row.querySelector('button:enabled')
      next.focus()
    }
    status.textContent = `Fotografie je na pozici ${to + 1} z ${photos.length}.`
  }
  function photoRow(photo, index) {
    const earlier = button('↑', () => move(index, index - 1, 'earlier'), 'small')
    const later = button('↓', () => move(index, index + 1, 'later'), 'small')
    for (const [control, key, title] of [[earlier, 'earlier', 'Posunout dříve'], [later, 'later', 'Posunout později']]) {
      control.dataset.move = key
      control.title = title
      control.setAttribute('aria-label', title)
    }
    earlier.disabled = index === 0
    later.disabled = index === photos.length - 1
    const remove = button('Odebrat', () => {
      photos.splice(index, 1)
      render()
      const next = list.children[Math.min(index, photos.length - 1)]
      const focus = next?.querySelector('.danger') || upload
      focus.focus()
      status.textContent = 'Fotografie odebrána.'
    }, 'small danger')
    const handle = el('span', { class: 'gallery-drag-handle', 'aria-hidden': 'true' },
      el('img', { src: photo.url.startsWith('/') ? photo.url : '/' + photo.url, alt: '', draggable: 'false' }))
    const row = el('li', { draggable: 'true' }, handle,
      el('div', {}, el('strong', {}, index === 0 ? 'Hlavní fotografie' : `Fotografie ${index + 1}`),
        photo.name ? el('small', {}, photo.name) : null),
      el('div', { class: 'gallery-actions' }, earlier, later, remove))
    row.addEventListener('dragstart', event => {
      if (editor.disabled) { event.preventDefault(); return }
      dragged = index
      event.dataTransfer.effectAllowed = 'move'
      event.dataTransfer.setData('text/plain', String(index + 1))
    })
    row.addEventListener('dragover', event => {
      if (editor.disabled || dragged === null || dragged === index) return
      event.preventDefault()
      event.dataTransfer.dropEffect = 'move'
      row.classList.add('drop-target')
    })
    row.addEventListener('dragleave', event => {
      if (!row.contains(event.relatedTarget)) row.classList.remove('drop-target')
    })
    row.addEventListener('drop', event => {
      event.preventDefault()
      if (dragged !== null) move(dragged, index)
      dragged = null
    })
    row.addEventListener('dragend', () => {
      dragged = null
      list.querySelector('.drop-target')?.classList.remove('drop-target')
    })
    return row
  }
  // Touch and pen use the thumbnail as a handle so the rest of the dialog can scroll.
  let touch = null
  let scrollFrame = 0
  function touchTarget() {
    const row = document.elementFromPoint(touch.x, touch.y)?.closest('li')
    return row?.parentElement === list ? row : null
  }
  function markTouchTarget() {
    const target = touchTarget()
    list.querySelector('.drop-target')?.classList.remove('drop-target')
    if (target && target !== touch.source) target.classList.add('drop-target')
  }
  function scrollAtEdge() {
    cancelAnimationFrame(scrollFrame)
    if (!touch || !dialog.open || !list.isConnected) return
    const bounds = dialog.getBoundingClientRect()
    const heading = dialog.querySelector('.dialog-head').getBoundingClientRect()
    const edge = 40
    const distance = touch.y < heading.bottom + edge ? touch.y - heading.bottom - edge
      : Math.max(0, touch.y - bounds.bottom + edge)
    if (!distance) return
    const previous = dialog.scrollTop
    dialog.scrollTop += Math.sign(distance) * Math.min(12, Math.ceil(Math.abs(distance) / 3))
    if (dialog.scrollTop !== previous) {
      markTouchTarget()
      scrollFrame = requestAnimationFrame(scrollAtEdge)
    }
  }
  list.addEventListener('pointerdown', event => {
    const handle = event.target.closest('.gallery-drag-handle')
    if (event.pointerType === 'mouse' || !event.isPrimary || !handle || editor.disabled || photos.length < 2) return
    event.preventDefault()
    const source = handle.closest('li')
    source.draggable = false
    source.classList.add('dragging')
    touch = { id: event.pointerId, source, x: event.clientX, y: event.clientY }
    list.setPointerCapture(event.pointerId)
  })
  list.addEventListener('pointermove', event => {
    if (touch?.id !== event.pointerId) return
    touch.x = event.clientX
    touch.y = event.clientY
    markTouchTarget()
    scrollAtEdge()
  })
  function endTouch(event) {
    if (touch?.id !== event.pointerId) return
    const rows = Array.from(list.children)
    const from = rows.indexOf(touch.source)
    touch.x = event.clientX
    touch.y = event.clientY
    const to = event.type === 'pointerup' ? rows.indexOf(touchTarget()) : -1
    touch.source.draggable = true
    touch.source.classList.remove('dragging')
    touch = null
    cancelAnimationFrame(scrollFrame)
    list.querySelector('.drop-target')?.classList.remove('drop-target')
    if (from >= 0 && to >= 0) move(from, to)
  }
  list.addEventListener('pointerup', endTouch)
  list.addEventListener('pointercancel', endTouch)
  list.addEventListener('lostpointercapture', endTouch)
  function render() {
    list.replaceChildren(...photos.map(photoRow))
    emptyList.hidden = photos.length > 0
    cover.value = photos[0]?.url || ''
    cover.setCustomValidity('')
  }
  function applyCover() {
    const value = cover.value.trim()
    if (value === (photos[0]?.url || '')) return true
    let problem = ''
    if (value.startsWith('//') || /[:\\<>"'\s]/.test(value) || value.split('/').includes('..')) {
      problem = 'Zadejte místní cestu k obrázku bez nadřazených složek.'
    } else if (photos.slice(1).some(photo => photo.url === value)) {
      problem = 'Tato fotografie je již v galerii. Na první místo ji přesuňte šipkou.'
    }
    cover.setCustomValidity(problem)
    if (problem) {
      coverOptions.open = true
      cover.reportValidity()
      return false
    }
    photos.splice(0, 1, ...(value ? [{ url: value, name: '' }] : []))
    render()
    return true
  }
  cover.addEventListener('input', () => cover.setCustomValidity(''))
  cover.addEventListener('change', applyCover)
  upload.addEventListener('change', async () => {
    const files = Array.from(upload.files)
    upload.value = ''
    if (!files.length || editor.disabled) return
    editor.disabled = true
    submit.disabled = true
    errors.replaceChildren()
    errors.hidden = true
    let added = 0
    try {
      for (const [index, file] of files.entries()) {
        if (!dialog.open || !editor.isConnected) return
        status.textContent = `Nahrávám ${index + 1} z ${files.length}: ${file.name}`
        try {
          if (file.size > imageUploadLimitMiB * 1024 * 1024) throw new Error(imageUploadSizeError)
          const { url } = await api('/api/admin/images', { method: 'POST', headers: { 'Content-Type': 'application/octet-stream' }, body: file })
          if (!url) throw new Error('Server nevrátil cestu k fotografii. Zkuste soubor nahrát znovu.')
          photos.push({ url, name: file.name })
          added++
          render()
        } catch (error) {
          errors.append(el('li', {}, `${file.name}: ${error.message}`))
          errors.hidden = false
        }
      }
      status.textContent = added === 1 ? 'Fotografie je nahraná. Změny potvrďte uložením zboží.'
        : added > 1 ? `Počet přidaných fotografií: ${added}. Změny potvrďte uložením zboží.` : ''
    } finally {
      submit.disabled = false
      editor.disabled = false
    }
  })
  render()
  return { editor, readImages() {
    if (!applyCover()) throw new Error(cover.validationMessage)
    return photos.map(photo => photo.url)
  } }
}
