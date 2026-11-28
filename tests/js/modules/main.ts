import { greet, type Greeting } from "./greet.js"
import { twice } from "../shared/twice.ts"

interface Point {
  readonly x: number
  readonly y: number
}

const origin: Point = { x: 0, y: 0 }
const greeting: Greeting = greet("nerv")

console.log(greeting.text, twice(21), origin satisfies Point)
