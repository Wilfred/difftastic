comptime MAX_SIZE = 10


fn greet(name: String) -> String:
    return "hello " + name


struct Point[T: Copy]:
    var x: T
    var y: T

    fn __init__(out self, x: T, y: T):
        self.x = x
        self.y = y

    fn norm(self) -> T:
        return self.x + self.y
