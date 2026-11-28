export type Greeting = {
  readonly text: string
}

export const greet = (name: string): Greeting => {
  return { text: `hello, ${name}` }
}
