package main
import "fmt"
func main() {
    a := make([]byte, 4)
    i := 10
    a[i] = 65
    fmt.Println("unreachable")
}
