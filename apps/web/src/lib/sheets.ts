/** Pictures of the documents in content/desk, drawn by Mdow. See scripts/capture-desk.sh. */
const images = import.meta.glob<string>('../assets/landing/*.webp', {
  eager: true,
  query: '?url',
  import: 'default',
})

export const sheet = (name: string) => images[`../assets/landing/${name}.webp`]
