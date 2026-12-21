package main
import "fmt"
func collatz(n int64) int64 {
    steps, x := int64(0), n
    for x != 1 {
        if x%2 == 0 { x /= 2 } else { x = 3*x + 1 }
        steps++
    }
    return steps
}
func main() {
    total := int64(0)
    for i := int64(1); i <= 100000; i++ { total += collatz(i) }
    fmt.Println(total)
}
