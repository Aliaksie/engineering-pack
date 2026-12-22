package com.acme.web;

import org.junit.jupiter.api.Test;

class ReceiptPrinterTest {
    @Test
    void printsTheStatus() {
        ReceiptPrinter printer = new ReceiptPrinter();
        printer.print(new OrderResponse("A1", "OPEN", "NEW"));
    }
}
