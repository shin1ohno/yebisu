from pydantic import BaseModel, Field


class Line(BaseModel):
    sku: str
    quantity: int = Field(ge=1, le=999)
    unit_price: int = Field(ge=0)


class Order(BaseModel):
    email: str
    lines: list[Line]
    coupon: str | None = None
    country: str = "JP"


class Refund(BaseModel):
    lines: list[int]
    reason: str = ""
