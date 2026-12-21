package main
import ("fmt"; "os")
func main() {
    data, err := os.ReadFile("input.txt")
    if err != nil { panic(err) }
    lines, words := 0, 0
    inword := false
    for _, b := range data {
        if b == '\n' { lines++ }
        if b == ' ' || b == '\n' || b == '\t' || b == '\r' { inword = false } else if !inword { words++; inword = true }
    }
    fmt.Println(lines); fmt.Println(words); fmt.Println(len(data))
}
