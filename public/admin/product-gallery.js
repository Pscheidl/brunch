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
  enableReordering(list, () => !editor.disabled && photos.length > 1, move)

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
    const handle = el('span', { class: 'gallery-drag-handle', 'data-drag-handle': true, 'aria-hidden': 'true' },
      el('img', { src: photo.url.startsWith('/') ? photo.url : '/' + photo.url, alt: '', draggable: 'false' }))
    return el('li', { draggable: 'true' }, handle,
      el('div', {}, el('strong', {}, index === 0 ? 'Hlavní fotografie' : `Fotografie ${index + 1}`),
        photo.name ? el('small', {}, photo.name) : null),
      el('div', { class: 'gallery-actions' }, earlier, later, remove))
  }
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
