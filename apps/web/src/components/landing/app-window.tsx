import { cn } from '~/lib/utils'
import { Screenshot, type ScreenshotName } from './screenshot'

interface AppWindowProps {
  name: ScreenshotName
  alt: string
  priority?: boolean
  className?: string
}

/** A capture of the whole app window, which draws its own toolbar, in a window frame. */
export function AppWindow({ name, alt, priority, className }: AppWindowProps) {
  return (
    <div className={cn('window-frame relative overflow-hidden', className)}>
      <Screenshot name={name} alt={alt} priority={priority} />
    </div>
  )
}
