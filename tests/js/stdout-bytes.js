// Bytes go to stdout and stderr as they are, so a binary protocol can be spoken on them.
process.stdout.write(new Uint8Array([1, 255, 0, 10]))
process.stdout.write("text\n")
process.stdout.write(Buffer.from([200, 201]))
process.stderr.write(new Uint8Array([254, 10]))
