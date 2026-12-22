package com.acme.shop;

import org.junit.jupiter.api.Test;

class HandlerTest {
    @Test
    void savesTheOrder() {
        Handler handler = new Handler(new MemoryStore());
        handler.handle();
    }
}
