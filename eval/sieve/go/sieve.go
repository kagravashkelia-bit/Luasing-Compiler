package main
import "fmt"
func main() {
    const n = 65536
    c := make([]bool, n+1)
    count := 0
    for i := 2; i <= n; i++ {
        if !c[i] {
            count++
            for j := int64(i) * int64(i); j <= int64(n); j += int64(i) { c[int(j)] = true }
        }
    }
    fmt.Println(count)
}
