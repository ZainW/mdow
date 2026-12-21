import { fireEvent, render } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { DocsSearchDialog } from '../docs-search'

vi.mock('@tanstack/react-router', () => ({ useNavigate: () => vi.fn() }))

describe('DocsSearchDialog', () => {
  it('opens on the shortcut, but not behind an open drawer', () => {
    const onOpenChange = vi.fn()
    render(<DocsSearchDialog entries={[]} open={false} onOpenChange={onOpenChange} />)
    const drawer = document.body.appendChild(document.createElement('div'))
    drawer.setAttribute('data-open', 'true')
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true })
    expect(onOpenChange).not.toHaveBeenCalled()
    drawer.remove()
    fireEvent.keyDown(window, { key: 'k', ctrlKey: true })
    expect(onOpenChange).toHaveBeenCalledWith(true)
  })
})
