type User = {
  readonly name: string
}

const nameOf = (user: User | null): string => {
  if (!user) throw new Error(`no user given`)

  return user.name
}

console.log(nameOf({ name: "ok" }))
nameOf(null)
