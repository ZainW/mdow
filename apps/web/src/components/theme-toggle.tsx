import { useTheme } from '~/hooks/use-theme'
import { MoonIcon, SunIcon } from './icons'

export function ThemeToggle() {
  const { theme, toggleTheme } = useTheme()

  return (
    <button
      type="button"
      onClick={toggleTheme}
      className="btn btn-ghost relative size-11 rounded-lg sm:size-10 p-0"
      aria-label={`Switch to ${theme === 'dark' ? 'light' : 'dark'} mode`}
    >
      {/* Both icons are rendered and swapped with CSS so the server render
          and the hydrated render match regardless of the stored theme. */}
      <SunIcon className="absolute size-[18px] opacity-0 dark:opacity-100" />
      <MoonIcon className="absolute size-[18px] dark:opacity-0" />
    </button>
  )
}
